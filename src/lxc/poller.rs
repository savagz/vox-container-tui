use std::time::Duration;

use tokio::sync::{mpsc, watch};

use crate::config::Config;
use crate::event::AppEvent;

use super::cli::Target;
use super::{Backend, Inventory, fixtures, query};

#[derive(Clone, Copy)]
enum Resource {
    Instances,
    Inventory,
}

/// Arranca las dos tareas de refresco en background, cada una con su propio
/// intervalo (`poll.instances_secs` / `poll.inventory_secs`). Guardar en el panel
/// de configuración empuja los intervalos nuevos por `config_rx` — recarga en
/// caliente, sin reiniciar el proceso. `project_rx` hace lo mismo con el
/// proyecto elegido.
pub fn spawn(
    backend: Backend,
    config_rx: watch::Receiver<Config>,
    project_rx: watch::Receiver<Option<String>>,
    tx: mpsc::Sender<AppEvent>,
) {
    spawn_loop(backend, config_rx.clone(), project_rx.clone(), tx.clone(), Resource::Instances);
    spawn_loop(backend, config_rx, project_rx, tx, Resource::Inventory);
}

fn spawn_loop(
    backend: Backend,
    mut config_rx: watch::Receiver<Config>,
    mut project_rx: watch::Receiver<Option<String>>,
    tx: mpsc::Sender<AppEvent>,
    resource: Resource,
) {
    tokio::spawn(async move {
        loop {
            let cfg = config_rx.borrow().clone();
            let project = project_rx.borrow().clone();
            let project = project.as_deref();
            let timeout_secs = cfg.ui.command_timeout_secs;
            let lang = cfg.ui.language;
            let interval_secs = match resource {
                Resource::Instances => cfg.poll.instances_secs,
                Resource::Inventory => cfg.poll.inventory_secs,
            };

            let poll = async {
                match resource {
                    Resource::Instances => poll_instances(backend, project, lang, timeout_secs, &tx).await,
                    Resource::Inventory => poll_inventory(backend, project, lang, timeout_secs, &tx).await,
                }
            };
            // Cambiar de proyecto corta la lectura en curso: su resultado ya no
            // sirve y esperarla dejaría el tablero vacío más tiempo.
            tokio::select! {
                _ = poll => {}
                Ok(()) = project_rx.changed() => continue,
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(interval_secs.max(1))) => {}
                _ = config_rx.changed() => {}
                Ok(()) = project_rx.changed() => {}
            }
        }
    });
}

/// Localiza el error para la UI y deja el detalle completo (sin truncar, en
/// español fijo vía `Display`) en el log de la app — es la única forma de leer
/// el mensaje entero si no entra en el banner del header.
fn report_error(e: &super::cli::LxcError, lang: crate::i18n::Lang) -> String {
    tracing::error!(error = %e, "lxc daemon error");
    e.localized(lang)
}

async fn send(tx: &mpsc::Sender<AppEvent>, project: Option<&str>, event: AppEvent) {
    let project = project.map(str::to_string);
    let _ = tx.send(AppEvent::Scoped { project, event: Box::new(event) }).await;
}

/// `pub(crate)` (no sólo de uso interno del loop): `main.rs` también la llama
/// después de una acción exitosa (`spawn_action`), para refrescar ya mismo en
/// vez de esperar al próximo tick de `poll.instances_secs`.
pub(crate) async fn poll_instances(
    backend: Backend,
    project: Option<&str>,
    lang: crate::i18n::Lang,
    timeout_secs: u64,
    tx: &mpsc::Sender<AppEvent>,
) {
    if backend.fixtures {
        send(tx, project, AppEvent::InstancesUpdated(fixtures::instances_in(project))).await;
        return;
    }
    let Some(cli) = backend.cli else {
        send(tx, project, AppEvent::LxcError(report_error(&super::cli::LxcError::NotInstalled, lang))).await;
        return;
    };
    let target = Target { cli, project: project.map(str::to_string) };
    match query::list_instances(&target, timeout_secs).await {
        Ok(instances) => {
            send(tx, project, AppEvent::InstancesUpdated(instances)).await;
        }
        Err(e) => {
            send(tx, project, AppEvent::LxcError(report_error(&e, lang))).await;
        }
    }
}

/// `pub(crate)`: mismo motivo que `poll_instances`, `main.rs` la usa para
/// refrescar el inventario (pools/volúmenes/imágenes/perfiles/redes) al toque
/// después de una acción exitosa.
pub(crate) async fn poll_inventory(
    backend: Backend,
    project: Option<&str>,
    lang: crate::i18n::Lang,
    timeout_secs: u64,
    tx: &mpsc::Sender<AppEvent>,
) {
    if backend.fixtures {
        let inventory = Inventory {
            server: Some(fixtures::server_info()),
            networks: fixtures::networks(),
            images: fixtures::images(),
            pools: fixtures::pools(),
            volumes: fixtures::volumes(),
            profiles: fixtures::profiles(),
            projects: fixtures::projects(),
            current_project: Some(super::DEFAULT_PROJECT.to_string()),
        };
        send(tx, project, AppEvent::InventoryUpdated(inventory)).await;
        return;
    }
    let Some(cli) = backend.cli else {
        // Ya se reportó "no instalado" desde poll_instances; no hay que repetirlo.
        return;
    };
    let target = Target { cli, project: project.map(str::to_string) };
    let (inventory, error) = query::inventory(&target, timeout_secs).await;
    send(tx, project, AppEvent::InventoryUpdated(inventory)).await;
    if let Some(e) = error {
        send(tx, project, AppEvent::LxcError(report_error(&e, lang))).await;
    }
}
