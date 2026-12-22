mod app;
mod clock;
mod config;
mod deps;
mod event;
mod i18n;
mod keys;
mod logging;
mod lxc;
mod setup;
mod sysmon;
mod theme;
mod ui;

use std::time::Duration;

use app::{App, PendingAction, Reload};
use color_eyre::Result;
use config::Config;
use crossterm::event::{Event, EventStream};
use event::AppEvent;
use futures_util::StreamExt;
use i18n::{Key, Lang};
use lxc::cli::Target;
use lxc::Backend;
use setup::{SystemCheckMode, SystemCheckOutcome, SystemCheckState};
use theme::{Status, Theme};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

const USAGE: &str = "voxcontainer-tui: TUI para administrar instancias LXD/Incus

USO:
    voxcontainer-tui [OPCIONES]

OPCIONES:
    -V, --version    Muestra la versión y sale
    -h, --help       Muestra esta ayuda y sale

ENTORNO:
    VOXCONTAINER_FIXTURES=1    Fuerza el modo fixtures (datos falsos, sin daemon)";

/// Atiende `--version`/`--help` antes de tocar la terminal: así `install.sh`
/// puede comprobar la instalación sin abrir la TUI. Devuelve `true` si ya
/// respondió y hay que salir.
fn handle_cli_args() -> bool {
    match std::env::args().nth(1).as_deref() {
        Some("-V" | "--version") => {
            println!("voxcontainer-tui {}", env!("CARGO_PKG_VERSION"));
            true
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            true
        }
        _ => false,
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    if handle_cli_args() {
        return Ok(());
    }
    color_eyre::install()?;
    let _log_guard = logging::init()?;

    let mut terminal = ratatui::init();
    let result = run(&mut terminal).await;
    ratatui::restore();
    result
}

async fn run(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let (tx, mut rx) = mpsc::channel::<AppEvent>(100);
    let mut input = Input::new(tx.clone());
    input.start();
    spawn_signal_task(tx.clone());

    // La config se carga antes que nada (aunque el tablero recién exista después
    // del gate) porque el idioma elegido tiene que aplicarse ya al wizard de
    // verificación, no sólo al tablero.
    let config = Config::load().ok().flatten().unwrap_or_default();

    // La ventana de verificación bloquea el paso al tablero mientras haya
    // chequeos bloqueantes en rojo (binario, daemon, permiso de socket) — a
    // diferencia de otras TUIs de la familia VOXPBX, acá no hay credenciales que
    // pedir: lo único que puede impedir arrancar es que LXD/Incus no esté listo.
    let mut system_check = SystemCheckState::new(config.ui.language);
    if !system_check.report.all_blocking_ok() {
        match run_gate(terminal, &mut rx, &mut input, &mut system_check).await? {
            GateResult::Continue => {}
            GateResult::Quit => return Ok(()),
        }
    }

    run_app(terminal, config, system_check, tx, rx, input).await
}

/// La tarea que lee el teclado tiene que poder pararse: mientras corre `sudo` (o
/// `lxc exec`) la terminal es del comando, y dos lectores compitiendo por el
/// mismo tty se comen las teclas del usuario (incluida la contraseña).
struct Input {
    tx: mpsc::Sender<AppEvent>,
    handle: Option<JoinHandle<()>>,
}

impl Input {
    fn new(tx: mpsc::Sender<AppEvent>) -> Self {
        Self { tx, handle: None }
    }

    fn start(&mut self) {
        if self.handle.is_none() {
            self.handle = Some(spawn_input_task(self.tx.clone()));
        }
    }

    fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

enum GateResult {
    Continue,
    Quit,
}

/// Wizard a pantalla completa: se queda acá hasta que el usuario resuelva los
/// chequeos bloqueantes, decida avanzar igual (`a`), o cancele (`Esc`/`q`).
async fn run_gate(
    terminal: &mut ratatui::DefaultTerminal,
    rx: &mut mpsc::Receiver<AppEvent>,
    input: &mut Input,
    state: &mut SystemCheckState,
) -> Result<GateResult> {
    let theme = Theme::default();
    terminal.draw(|frame| ui::setup::render_gate(frame, frame.area(), state, &theme))?;

    while let Some(event) = rx.recv().await {
        match event {
            AppEvent::Key(key) => match state.on_key(key, SystemCheckMode::Gate) {
                SystemCheckOutcome::None => {}
                SystemCheckOutcome::Recheck => state.recheck(),
                SystemCheckOutcome::RunFix(cmd) => {
                    state.notice = Some(run_fix(terminal, &cmd, input, state.lang));
                    state.recheck();
                }
                SystemCheckOutcome::Continue => return Ok(GateResult::Continue),
                SystemCheckOutcome::Cancel => return Ok(GateResult::Quit),
            },
            AppEvent::Shutdown => return Ok(GateResult::Quit),
            _ => {}
        }
        terminal.draw(|frame| ui::setup::render_gate(frame, frame.area(), state, &theme))?;
    }

    Ok(GateResult::Quit)
}

async fn run_app(
    terminal: &mut ratatui::DefaultTerminal,
    config: Config,
    system_check: SystemCheckState,
    tx: mpsc::Sender<AppEvent>,
    mut rx: mpsc::Receiver<AppEvent>,
    mut input: Input,
) -> Result<()> {
    let tick_rate = Duration::from_millis(config.ui.tick_rate_ms);
    let backend = Backend::detect();

    let (config_tx, config_rx) = watch::channel(config.clone());
    let (project_tx, project_rx) = watch::channel(None);

    spawn_tick_task(tx.clone(), tick_rate);
    sysmon::spawn(tx.clone());
    lxc::poller::spawn(backend, config_rx, project_rx, tx.clone());

    let mut app = App::new(config, Reload { config: config_tx, project: project_tx }, backend, system_check);

    terminal.draw(|frame| ui::draw(frame, &app))?;

    while let Some(event) = rx.recv().await {
        app.on_event(event);

        if let Some(pending) = app.take_pending() {
            match pending {
                PendingAction::RunFix(cmd) => {
                    app.system_check.notice = Some(run_fix(terminal, &cmd, &mut input, app.lang));
                    app.system_check.recheck();
                }
                PendingAction::Console(name) => {
                    let message = match backend.cli {
                        Some(cli) => {
                            let target = Target { cli, project: app.project.clone() };
                            run_console(terminal, &target, &name, &mut input, app.lang)
                        }
                        None => i18n::t(app.lang, Key::MainNoRealBackend).to_string(),
                    };
                    app.toast = Some((message, Status::Info));
                }
                other => {
                    let timeout_secs = app.config.ui.command_timeout_secs;
                    spawn_action(backend, app.project.clone(), timeout_secs, app.lang, other, tx.clone());
                },
            }
        }

        if app.should_quit {
            break;
        }
        terminal.draw(|frame| ui::draw(frame, &app))?;
    }

    Ok(())
}

enum ActionOutcome {
    Done(String),
    Log { name: String, log: String },
    Info { name: String, info: String },
    RemoteCatalog(Vec<lxc::CatalogImage>),
}

fn spawn_action(
    backend: Backend,
    project: Option<String>,
    timeout_secs: u64,
    lang: Lang,
    action: PendingAction,
    tx: mpsc::Sender<AppEvent>,
) {
    // El catálogo remoto no comparte el toast genérico: un error acá tiene que
    // llegar al modal de descarga (que si no se queda pegado en "cargando…"),
    // no a la barra de avisos.
    let is_remote_fetch = matches!(action, PendingAction::FetchRemoteImages);
    tokio::spawn(async move {
        let scoped = |event| AppEvent::Scoped { project: project.clone(), event: Box::new(event) };
        match execute_action(backend, project.clone(), timeout_secs, lang, action).await {
            Ok(ActionOutcome::Done(message)) => {
                let _ = tx.send(AppEvent::ActionResult { message, ok: true }).await;
                // Sin esto, start/stop/crear/borrar/etc. sólo se veían
                // reflejados en la tabla recién en el próximo tick del
                // poller (`poll.instances_secs`/`poll.inventory_secs`,
                // hasta varios segundos) — refresca ya mismo, el tick
                // periódico sigue andando igual como respaldo.
                tokio::join!(
                    lxc::poller::poll_instances(backend, project.as_deref(), lang, timeout_secs, &tx),
                    lxc::poller::poll_inventory(backend, project.as_deref(), lang, timeout_secs, &tx),
                );
            }
            Ok(ActionOutcome::Log { name, log }) => {
                let _ = tx.send(scoped(AppEvent::InstanceLog { name, log })).await;
            }
            Ok(ActionOutcome::Info { name, info }) => {
                let _ = tx.send(scoped(AppEvent::InstanceInfo { name, info })).await;
            }
            Ok(ActionOutcome::RemoteCatalog(catalog)) => {
                let _ = tx.send(AppEvent::RemoteImagesFetched(Ok(catalog))).await;
            }
            Err(message) => {
                if is_remote_fetch {
                    let _ = tx.send(AppEvent::RemoteImagesFetched(Err(message))).await;
                } else {
                    let _ = tx.send(AppEvent::ActionResult { message, ok: false }).await;
                }
            }
        }
    });
}

fn tpl1(lang: Lang, key: Key, a: &str) -> String {
    i18n::t(lang, key).replacen("{}", a, 1)
}

fn tpl2(lang: Lang, key: Key, a: &str, b: &str) -> String {
    i18n::t(lang, key).replacen("{}", a, 1).replacen("{}", b, 1)
}

/// Une la salida de `lxc info` y `lxc config show` bajo encabezados propios
/// para el popup de la pestaña CONTAINERS (tecla `i`) — dos comandos, un solo
/// texto scrolleable.
fn combine_info_and_config(info: String, config: String) -> String {
    format!("== lxc info ==\n{}\n== lxc config show ==\n{}", info.trim_end(), config.trim_end())
}

/// Une `lxc storage show` + `lxc storage info` + `lxc storage volume list`
/// bajo encabezados propios para el popup de la pestaña STORAGE (tecla `i`) —
/// mismo criterio que `combine_info_and_config`.
fn combine_storage_info(show: String, info: String, volumes: String) -> String {
    format!(
        "== lxc storage show ==\n{}\n== lxc storage info ==\n{}\n== lxc storage volume list ==\n{}",
        show.trim_end(),
        info.trim_end(),
        volumes
    )
}

/// Une `lxc network show` y `lxc network list-leases` bajo encabezados propios
/// para el popup de la pestaña NETWORK (tecla `i`).
fn combine_network_info(show: String, leases: String) -> String {
    format!("== lxc network show ==\n{}\n== lxc network list-leases ==\n{}", show.trim_end(), leases.trim_end())
}

/// Une `lxc project show` y `lxc project info` para el popup del selector de
/// proyectos (tecla `i`).
fn combine_project_info(show: String, info: String) -> String {
    format!("== lxc project show ==\n{}\n== lxc project info ==\n{}", show.trim_end(), info.trim_end())
}

/// Lista de volúmenes de un pool como texto plano para el popup combinado —
/// `- nombre (tipo, content_type)` por línea, o un aviso si el pool no tiene
/// ninguno.
/// `pool` no importa acá (todo lo que entra ya es de un único pool) — sólo
/// nombre/tipo/content_type, para no atar esta función a `VolumeEntry` ni a
/// `RawStorageVolume` en particular.
fn format_pool_volumes(lang: Lang, volumes: impl Iterator<Item = (String, String, String)>) -> String {
    let lines: Vec<String> =
        volumes.map(|(name, kind, content_type)| format!("- {name} ({kind}, {content_type})")).collect();
    if lines.is_empty() {
        i18n::t(lang, Key::StorageNoVolumesInPool).to_string()
    } else {
        lines.join("\n")
    }
}

/// Ejecuta una acción de escritura contra el backend real, o la simula en modo
/// fixtures (macOS sin LXD, o `VOXCONTAINER_FIXTURES=1`).
async fn execute_action(
    backend: Backend,
    project: Option<String>,
    timeout_secs: u64,
    lang: Lang,
    action: PendingAction,
) -> Result<ActionOutcome, String> {
    use lxc::{actions, fixtures, query};

    if backend.fixtures {
        return Ok(match action {
            PendingAction::FetchLog(name) => {
                let log = fixtures::instance_log(&name);
                ActionOutcome::Log { name, log }
            }
            PendingAction::FetchInfo(name) => {
                let info = fixtures::instance_info(&name);
                let config = fixtures::instance_config_show(&name);
                ActionOutcome::Info { name, info: combine_info_and_config(info, config) }
            }
            PendingAction::FetchProfileShow(name) => {
                let info = fixtures::profile_show(&name);
                ActionOutcome::Info { name, info }
            }
            PendingAction::FetchStorageInfo(pool) => {
                let show = fixtures::storage_show(&pool);
                let info = fixtures::storage_pool_info(&pool);
                let volumes = format_pool_volumes(
                    lang,
                    fixtures::volumes()
                        .into_iter()
                        .filter(|v| v.pool == pool)
                        .map(|v| (v.name, v.kind, v.content_type)),
                );
                ActionOutcome::Info { name: pool, info: combine_storage_info(show, info, volumes) }
            }
            PendingAction::FetchNetworkInfo(name) => {
                let show = fixtures::network_show(&name);
                let leases = fixtures::network_leases(&name);
                ActionOutcome::Info { name, info: combine_network_info(show, leases) }
            }
            PendingAction::FetchImageInfo(name) => {
                let info = fixtures::image_info(&name);
                ActionOutcome::Info { name, info }
            }
            PendingAction::FetchVolumeInfo { pool, volume } => {
                let info = fixtures::volume_show(&volume);
                ActionOutcome::Info { name: format!("{pool}/{volume}"), info }
            }
            PendingAction::FetchOperations => {
                ActionOutcome::Info { name: i18n::t(lang, Key::InfoTitleOperations).to_string(), info: fixtures::operation_list() }
            }
            PendingAction::FetchWarnings => {
                ActionOutcome::Info { name: i18n::t(lang, Key::InfoTitleWarnings).to_string(), info: fixtures::warning_list() }
            }
            PendingAction::FetchProjectInfo(name) => {
                let info = combine_project_info(fixtures::project_show(&name), fixtures::project_info(&name));
                ActionOutcome::Info { name, info }
            }
            PendingAction::FetchRemoteImages => ActionOutcome::RemoteCatalog(fixtures::remote_images()),
            other => ActionOutcome::Done(tpl1(lang, Key::MainFixturesSimulatedTemplate, describe(lang, &other))),
        });
    }

    let Some(cli) = backend.cli else {
        return Err(lxc::cli::LxcError::NotInstalled.localized(lang));
    };
    let target = &Target { cli, project };

    let timeout_secs = action_timeout(&action, timeout_secs);
    match action {
        PendingAction::Start(name) => {
            actions::start(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionStartedTemplate, &name)))
        }
        PendingAction::Stop(name) => {
            actions::stop(target, &name, false, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionStoppedTemplate, &name)))
        }
        PendingAction::ForceStop(name) => {
            actions::stop(target, &name, true, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionForceStoppedTemplate, &name)))
        }
        PendingAction::Resume(name) => {
            actions::resume(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionStartedTemplate, &name)))
        }
        PendingAction::Restart(name) => {
            actions::restart(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionRestartedTemplate, &name)))
        }
        PendingAction::Pause(name) => {
            actions::pause(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionPausedTemplate, &name)))
        }
        PendingAction::Launch { image, name, start: true, opts } => {
            actions::launch(target, &image, &name, &opts, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionLaunchedTemplate, &name, &image)))
        }
        PendingAction::Launch { image, name, start: false, opts } => {
            actions::init_stopped(target, &image, &name, &opts, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionCreatedStoppedTemplate, &name, &image)))
        }
        PendingAction::Copy { src, dst, project } => {
            actions::copy(target, &src, &dst, project.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(match project {
                Some(project) => tpl2(lang, Key::MainActionClonedToProjectTemplate, &src, &project),
                None => tpl2(lang, Key::MainActionClonedTemplate, &src, &dst),
            }))
        }
        PendingAction::MoveToProject { old, new, project } => {
            actions::move_to_project(target, &old, &new, &project, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionMovedToProjectTemplate, &old, &project)))
        }
        PendingAction::Rename { old, new } => {
            actions::rename(target, &old, &new, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionRenamedTemplate, &old, &new)))
        }
        PendingAction::SetConfigKeys { name, pairs } => {
            actions::set_config_keys(target, &name, &pairs, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionConfigKeysUpdatedTemplate, &name)))
        }
        PendingAction::Snapshot { name, snap } => {
            actions::snapshot(target, &name, &snap, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionSnapshotCreatedTemplate, &name, &snap)))
        }
        PendingAction::Restore { name, snap } => {
            actions::restore(target, &name, &snap, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionRestoredTemplate, &name, &snap)))
        }
        PendingAction::DeleteSnapshot { name, snap } => {
            actions::delete_snapshot(target, &name, &snap, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionSnapshotDeletedTemplate, &name, &snap)))
        }
        PendingAction::DeleteInstance(name) => {
            actions::delete_instance(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionDeletedTemplate, &name)))
        }
        PendingAction::SetLimits { name, cpu, memory } => {
            actions::set_limits(target, &name, cpu.as_deref(), memory.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionLimitsUpdatedTemplate, &name)))
        }
        PendingAction::SetImageAlias { fingerprint, old_alias, new_alias } => {
            if old_alias.as_deref() == Some(new_alias.as_str()) {
                return Ok(ActionOutcome::Done(i18n::t(lang, Key::ImagesAliasUnchanged).to_string()));
            }
            actions::set_image_alias(target, &fingerprint, old_alias.as_deref(), &new_alias, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(
                lang,
                Key::ImagesAliasUpdatedTemplate,
                &fingerprint.chars().take(12).collect::<String>(),
                &new_alias,
            )))
        }
        PendingAction::CreateProfile { name, description } => {
            actions::create_profile(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            if let Some(description) = description {
                actions::set_profile_description(target, &name, &description, timeout_secs)
                    .await
                    .map_err(|e| e.localized(lang))?;
            }
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionProfileCreatedTemplate, &name)))
        }
        PendingAction::DeleteProfile(name) => {
            actions::delete_profile(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionProfileDeletedTemplate, &name)))
        }
        PendingAction::SetProfileLimits { name, cpu, memory } => {
            actions::set_profile_limits(target, &name, cpu.as_deref(), memory.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionLimitsUpdatedTemplate, &name)))
        }
        PendingAction::FetchProfileShow(name) => {
            let info = query::profile_show(target, &name, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Info { name, info })
        }
        PendingAction::DeleteImage(fingerprint) => {
            actions::delete_image(target, &fingerprint, timeout_secs).await.map_err(|e| e.localized(lang))?;
            let label: String = fingerprint.chars().take(12).collect();
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionImageDeletedTemplate, &label)))
        }
        PendingAction::AssignProfiles { name, profiles } => {
            actions::assign_profiles(target, &name, &profiles, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(
                lang,
                Key::MainActionProfilesAssignedTemplate,
                &name,
                &profiles.join(","),
            )))
        }
        PendingAction::SetProfileDescription { name, description } => {
            actions::set_profile_description(target, &name, &description, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionProfileDescriptionUpdatedTemplate, &name)))
        }
        PendingAction::FetchLog(name) => {
            let log = query::instance_log(target, &name, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Log { name, log })
        }
        PendingAction::FetchInfo(name) => {
            // Un error en cualquiera de los dos comandos no debe tirar el popup
            // entero: se muestra el mensaje de error en la sección que falló y
            // se sigue mostrando la otra, como hace `query::inventory`.
            let info = match query::instance_info(target, &name, timeout_secs).await {
                Ok(s) => s,
                Err(e) => e.localized(lang),
            };
            let config = match query::instance_config_show(target, &name, timeout_secs).await {
                Ok(s) => s,
                Err(e) => e.localized(lang),
            };
            Ok(ActionOutcome::Info { name, info: combine_info_and_config(info, config) })
        }
        PendingAction::FetchRemoteImages => {
            let catalog = query::list_remote_catalog(target, lxc::DOWNLOAD_REMOTES, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::RemoteCatalog(catalog))
        }
        PendingAction::DownloadImage { reference, alias } => {
            actions::download_image(target, &reference, alias.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            let label = alias.unwrap_or(reference);
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionImageDownloadedTemplate, &label)))
        }
        PendingAction::CreateVolume { pool, name, size } => {
            actions::create_volume(target, &pool, &name, size.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeCreatedTemplate, &name, &pool)))
        }
        PendingAction::DeleteVolume { pool, name } => {
            actions::delete_volume(target, &pool, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeDeletedTemplate, &name, &pool)))
        }
        PendingAction::AttachVolume { pool, name, instance, path } => {
            actions::attach_volume(target, &pool, &name, &instance, &path, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeAttachedTemplate, &name, &instance)))
        }
        PendingAction::DetachVolume { pool, name, instance } => {
            actions::detach_volume(target, &pool, &name, &instance, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeDetachedTemplate, &name, &instance)))
        }
        PendingAction::CreatePool { name, driver, source } => {
            actions::create_pool(target, &name, &driver, source.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionPoolCreatedTemplate, &name, &driver)))
        }
        PendingAction::DeletePool(name) => {
            actions::delete_pool(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionPoolDeletedTemplate, &name)))
        }
        PendingAction::FetchStorageInfo(pool) => {
            let show = match query::storage_show(target, &pool, timeout_secs).await {
                Ok(s) => s,
                Err(e) => e.localized(lang),
            };
            let info = match query::storage_pool_info(target, &pool, timeout_secs).await {
                Ok(s) => s,
                Err(e) => e.localized(lang),
            };
            let volumes = match query::list_storage_volumes(target, &pool, timeout_secs).await {
                Ok(vols) => {
                    format_pool_volumes(lang, vols.into_iter().map(|v| (v.name, v.kind, v.content_type)))
                }
                Err(e) => e.localized(lang),
            };
            Ok(ActionOutcome::Info { name: pool, info: combine_storage_info(show, info, volumes) })
        }
        PendingAction::SetVolumeConfigKeys { pool, name, pairs } => {
            actions::set_volume_config_keys(target, &pool, &name, &pairs, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionVolumeConfigUpdatedTemplate, &name)))
        }
        PendingAction::RenameVolume { pool, old, new } => {
            actions::rename_volume(target, &pool, &old, &new, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeRenamedTemplate, &old, &new)))
        }
        PendingAction::ExportInstance { name, path } => {
            actions::export_instance(target, &name, &path, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionInstanceExportedTemplate, &name, &path)))
        }
        PendingAction::ImportBackup { path } => {
            actions::import_backup(target, &path, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionBackupImportedTemplate, &path)))
        }
        PendingAction::CreateNetwork { name, pairs } => {
            actions::create_network(target, &name, &pairs, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionNetworkCreatedTemplate, &name)))
        }
        PendingAction::AttachNetwork { network, instance, device } => {
            actions::attach_network(target, &network, &instance, device.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionNetworkAttachedTemplate, &network, &instance)))
        }
        PendingAction::DetachNetwork { network, instance, device } => {
            actions::detach_network(target, &network, &instance, device.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionNetworkDetachedTemplate, &network, &instance)))
        }
        PendingAction::OverrideDevice { name, device, pairs } => {
            actions::override_device(target, &name, &device, &pairs, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionDeviceOverriddenTemplate, &device, &name)))
        }
        PendingAction::UnsetConfigKeys { name, keys } => {
            actions::unset_config_keys(target, &name, &keys, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionConfigKeysUnsetTemplate, &name, &keys.join(","))))
        }
        PendingAction::TransferFile { name, push, local, remote, recursive } => {
            actions::transfer_file(target, push, &name, &local, &remote, recursive, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            let key = if push { Key::MainActionFilePushedTemplate } else { Key::MainActionFilePulledTemplate };
            Ok(ActionOutcome::Done(tpl2(lang, key, &local, &name)))
        }
        PendingAction::AddDevice { name, device, kind, pairs } => {
            actions::add_device(target, &name, &device, &kind, &pairs, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionDeviceAddedTemplate, &device, &name)))
        }
        PendingAction::RemoveDevice { name, device } => {
            actions::remove_device(target, &name, &device, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionDeviceRemovedTemplate, &device, &name)))
        }
        PendingAction::DeleteNetwork(name) => {
            actions::delete_network(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionNetworkDeletedTemplate, &name)))
        }
        PendingAction::SetNetworkKeys { name, pairs } => {
            actions::set_network_keys(target, &name, &pairs, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionNetworkConfigUpdatedTemplate, &name)))
        }
        PendingAction::FetchNetworkInfo(name) => {
            let show = match query::network_show(target, &name, timeout_secs).await {
                Ok(s) => s,
                Err(e) => e.localized(lang),
            };
            let leases = match query::network_leases(target, &name, timeout_secs).await {
                Ok(s) => s,
                Err(e) => e.localized(lang),
            };
            Ok(ActionOutcome::Info { name, info: combine_network_info(show, leases) })
        }
        PendingAction::PublishInstance { name, alias } => {
            actions::publish_instance(target, &name, alias.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionInstancePublishedTemplate, &name)))
        }
        PendingAction::FetchImageInfo(name) => {
            let info = query::image_info(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Info { name, info })
        }
        PendingAction::ExportImage { image, dir } => {
            actions::export_image(target, &image, &dir, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionImageExportedTemplate, &image, &dir)))
        }
        PendingAction::ImportImage { path, alias } => {
            actions::import_image(target, &path, alias.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionImageImportedTemplate, &path)))
        }
        PendingAction::FetchVolumeInfo { pool, volume } => {
            let info = query::volume_show(target, &pool, &volume, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Info { name: format!("{pool}/{volume}"), info })
        }
        PendingAction::SnapshotVolume { pool, volume, snap } => {
            actions::snapshot_volume(target, &pool, &volume, snap.as_deref(), timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeSnapshotTemplate, &volume, &pool)))
        }
        PendingAction::MoveVolume { pool, volume, dest_pool } => {
            actions::move_volume(target, &pool, &volume, &dest_pool, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl2(lang, Key::MainActionVolumeMovedTemplate, &volume, &dest_pool)))
        }
        PendingAction::FetchOperations => {
            let info = query::operation_list(target, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Info { name: i18n::t(lang, Key::InfoTitleOperations).to_string(), info })
        }
        PendingAction::FetchWarnings => {
            let info = query::warning_list(target, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Info { name: i18n::t(lang, Key::InfoTitleWarnings).to_string(), info })
        }
        PendingAction::CreateProject { name, description, config, pool, network } => {
            actions::create_project(target, &name, description.as_deref(), &config, timeout_secs)
                .await
                .map_err(|e| e.localized(lang))?;
            let created = Target { cli, project: Some(name.clone()) };
            actions::add_default_profile_devices(&created, pool.as_deref(), network.as_deref(), timeout_secs)
                .await
                .map_err(|e| tpl2(lang, Key::MainProjectIncompleteTemplate, &name, &e.localized(lang)))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionProjectCreatedTemplate, &name)))
        }
        PendingAction::SetProjectKeys { name, pairs } => {
            actions::set_project_keys(target, &name, &pairs, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionConfigKeysUpdatedTemplate, &name)))
        }
        PendingAction::DeleteProject(name) => {
            actions::delete_project(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            Ok(ActionOutcome::Done(tpl1(lang, Key::MainActionProjectDeletedTemplate, &name)))
        }
        PendingAction::FetchProjectInfo(name) => {
            let show = query::project_show(target, &name, timeout_secs).await.map_err(|e| e.localized(lang))?;
            let info =
                query::project_info(target, &name, timeout_secs).await.unwrap_or_else(|e| e.localized(lang));
            Ok(ActionOutcome::Info { name, info: combine_project_info(show, info) })
        }
        PendingAction::RunFix(_) | PendingAction::Console(_) => {
            Err(i18n::t(lang, Key::MainDescribeAction).to_string())
        }
    }
}

/// Timeout efectivo de cada acción: el configurado por el usuario
/// (`command_timeout_secs`, pensado para comandos locales rápidos) nunca baja,
/// pero las acciones de red, de datos o de apagado lo elevan a su piso.
fn action_timeout(action: &PendingAction, base: u64) -> u64 {
    let floor = match action {
        PendingAction::FetchRemoteImages | PendingAction::DownloadImage { .. } => lxc::DOWNLOAD_TIMEOUT_SECS,
        PendingAction::Launch { .. }
        | PendingAction::Copy { .. }
        | PendingAction::MoveToProject { .. }
        | PendingAction::Snapshot { .. }
        | PendingAction::Restore { .. }
        | PendingAction::DeleteSnapshot { .. }
        | PendingAction::DeleteInstance(_)
        | PendingAction::ExportInstance { .. }
        | PendingAction::ImportBackup { .. }
        | PendingAction::PublishInstance { .. }
        | PendingAction::ExportImage { .. }
        | PendingAction::ImportImage { .. }
        | PendingAction::TransferFile { .. }
        | PendingAction::SnapshotVolume { .. }
        | PendingAction::MoveVolume { .. } => lxc::LONG_OP_TIMEOUT_SECS,
        PendingAction::Start(_)
        | PendingAction::Stop(_)
        | PendingAction::ForceStop(_)
        | PendingAction::Restart(_) => {
            lxc::SHUTDOWN_TIMEOUT_SECS
        }
        _ => 0,
    };
    base.max(floor)
}

fn describe(lang: Lang, action: &PendingAction) -> &'static str {
    match action {
        PendingAction::Start(_) | PendingAction::Resume(_) => i18n::t(lang, Key::MainDescribeStart),
        PendingAction::Stop(_) => i18n::t(lang, Key::MainDescribeStop),
        PendingAction::ForceStop(_) => i18n::t(lang, Key::MainDescribeForceStop),
        PendingAction::DetachNetwork { .. } => i18n::t(lang, Key::MainDescribeDetachNetwork),
        PendingAction::OverrideDevice { .. } => i18n::t(lang, Key::MainDescribeOverrideDevice),
        PendingAction::Restart(_) => i18n::t(lang, Key::MainDescribeRestart),
        PendingAction::Pause(_) => i18n::t(lang, Key::MainDescribePause),
        PendingAction::Launch { .. } => i18n::t(lang, Key::MainDescribeLaunch),
        PendingAction::Copy { .. } => i18n::t(lang, Key::MainDescribeCopy),
        PendingAction::Rename { .. } => i18n::t(lang, Key::MainDescribeRename),
        PendingAction::MoveToProject { .. } => i18n::t(lang, Key::MainDescribeMoveToProject),
        PendingAction::SetConfigKeys { .. } => i18n::t(lang, Key::MainDescribeConfigKeys),
        PendingAction::Snapshot { .. } => "snapshot",
        PendingAction::Restore { .. } => i18n::t(lang, Key::MainDescribeRestore),
        PendingAction::DeleteSnapshot { .. } => i18n::t(lang, Key::MainDescribeDeleteSnapshot),
        PendingAction::DeleteInstance(_) => i18n::t(lang, Key::MainDescribeDelete),
        PendingAction::SetLimits { .. } => i18n::t(lang, Key::MainDescribeLimits),
        PendingAction::SetProfileLimits { .. } => i18n::t(lang, Key::MainDescribeLimits),
        PendingAction::SetImageAlias { .. } => i18n::t(lang, Key::MainDescribeAlias),
        PendingAction::CreateProfile { .. } => i18n::t(lang, Key::MainDescribeCreateProfile),
        PendingAction::DeleteProfile(_) => i18n::t(lang, Key::MainDescribeDeleteProfile),
        PendingAction::DeleteImage(_) => i18n::t(lang, Key::MainDescribeDeleteImage),
        PendingAction::AssignProfiles { .. } => i18n::t(lang, Key::MainDescribeAssignProfiles),
        PendingAction::SetProfileDescription { .. } => i18n::t(lang, Key::MainDescribeEditProfileDescription),
        PendingAction::DownloadImage { .. } => i18n::t(lang, Key::MainDescribeDownloadImage),
        PendingAction::FetchRemoteImages => i18n::t(lang, Key::MainDescribeFetchCatalog),
        PendingAction::CreateVolume { .. } => i18n::t(lang, Key::MainDescribeCreateVolume),
        PendingAction::DeleteVolume { .. } => i18n::t(lang, Key::MainDescribeDeleteVolume),
        PendingAction::AttachVolume { .. } => i18n::t(lang, Key::MainDescribeAttachVolume),
        PendingAction::DetachVolume { .. } => i18n::t(lang, Key::MainDescribeDetachVolume),
        PendingAction::CreatePool { .. } => i18n::t(lang, Key::MainDescribeCreatePool),
        PendingAction::DeletePool(_) => i18n::t(lang, Key::MainDescribeDeletePool),
        PendingAction::SetVolumeConfigKeys { .. } => i18n::t(lang, Key::MainDescribeConfigKeys),
        PendingAction::RenameVolume { .. } => i18n::t(lang, Key::MainDescribeRename),
        PendingAction::ExportInstance { .. } => i18n::t(lang, Key::MainDescribeExport),
        PendingAction::ImportBackup { .. } => i18n::t(lang, Key::MainDescribeImport),
        PendingAction::CreateNetwork { .. } => i18n::t(lang, Key::MainDescribeCreateNetwork),
        PendingAction::AttachNetwork { .. } => i18n::t(lang, Key::MainDescribeAttachNetwork),
        PendingAction::UnsetConfigKeys { .. } => i18n::t(lang, Key::MainDescribeUnset),
        PendingAction::TransferFile { .. } => i18n::t(lang, Key::MainDescribeTransferFile),
        PendingAction::AddDevice { .. } => i18n::t(lang, Key::MainDescribeAddDevice),
        PendingAction::RemoveDevice { .. } => i18n::t(lang, Key::MainDescribeRemoveDevice),
        PendingAction::DeleteNetwork(_) => i18n::t(lang, Key::MainDescribeDeleteNetwork),
        PendingAction::SetNetworkKeys { .. } => i18n::t(lang, Key::MainDescribeConfigKeys),
        PendingAction::PublishInstance { .. } => i18n::t(lang, Key::MainDescribePublish),
        PendingAction::ExportImage { .. } => i18n::t(lang, Key::MainDescribeExportImage),
        PendingAction::ImportImage { .. } => i18n::t(lang, Key::MainDescribeImportImage),
        PendingAction::SnapshotVolume { .. } => i18n::t(lang, Key::MainDescribeSnapshotVolume),
        PendingAction::MoveVolume { .. } => i18n::t(lang, Key::MainDescribeMoveVolume),
        PendingAction::CreateProject { .. } => i18n::t(lang, Key::MainDescribeCreateProject),
        PendingAction::SetProjectKeys { .. } => i18n::t(lang, Key::MainDescribeConfigKeys),
        PendingAction::DeleteProject(_) => i18n::t(lang, Key::MainDescribeDeleteProject),
        PendingAction::FetchStorageInfo(_)
        | PendingAction::FetchNetworkInfo(_)
        | PendingAction::FetchImageInfo(_)
        | PendingAction::FetchVolumeInfo { .. }
        | PendingAction::FetchProjectInfo(_)
        | PendingAction::FetchOperations
        | PendingAction::FetchWarnings => i18n::t(lang, Key::MainDescribeAction),
        PendingAction::FetchLog(_)
        | PendingAction::FetchInfo(_)
        | PendingAction::FetchProfileShow(_)
        | PendingAction::RunFix(_)
        | PendingAction::Console(_) => i18n::t(lang, Key::MainDescribeAction),
    }
}

/// Sale de la pantalla alterna, corre el comando de remediación heredando la
/// terminal (para que `sudo` pueda pedir la contraseña), y vuelve a entrar.
fn run_fix(terminal: &mut ratatui::DefaultTerminal, command: &[String], input: &mut Input, lang: Lang) -> String {
    input.stop();
    ratatui::restore();

    println!("\n>> {}\n", deps::command_line(command));
    let outcome = deps::run_fix(command);

    println!("\n{}", i18n::t(lang, Key::MainPressEnterToReturn));
    let mut discard = String::new();
    let _ = std::io::stdin().read_line(&mut discard);

    *terminal = ratatui::init();
    input.start();

    match outcome {
        Ok(true) => i18n::t(lang, Key::MainFixDone).to_string(),
        Ok(false) => i18n::t(lang, Key::MainFixError).to_string(),
        Err(e) => tpl1(lang, Key::MainFixExecErrTemplate, &e.to_string()),
    }
}

/// Igual que `run_fix` pero para `lxc exec`: abre una shell dentro del
/// contenedor, heredando la terminal real — `lxc exec` necesita el tty.
fn run_console(
    terminal: &mut ratatui::DefaultTerminal,
    target: &Target,
    name: &str,
    input: &mut Input,
    lang: Lang,
) -> String {
    input.stop();
    ratatui::restore();

    let args = target.args(&["exec", name, "--", "sh", "-c", "exec bash || exec sh"]);
    println!("\n>> {} {}\n", target.cli.binary(), args.join(" "));
    let status = std::process::Command::new(target.cli.binary())
        .args(&args)
        .status();

    println!("\n{}", i18n::t(lang, Key::MainPressEnterToReturn));
    let mut discard = String::new();
    let _ = std::io::stdin().read_line(&mut discard);

    *terminal = ratatui::init();
    input.start();

    match status {
        Ok(s) if s.success() => i18n::t(lang, Key::MainConsoleClosed).to_string(),
        Ok(_) => i18n::t(lang, Key::MainConsoleError).to_string(),
        Err(e) => tpl1(lang, Key::MainConsoleOpenErrTemplate, &e.to_string()),
    }
}

fn spawn_input_task(tx: mpsc::Sender<AppEvent>) -> JoinHandle<()> {
    tokio::spawn(forward_input(EventStream::new(), tx))
}

/// Reenvía las teclas al bucle principal. Si la terminal deja de entregar
/// eventos (error de lectura o fin del stream) se pide salir: sin teclado la
/// TUI no se podría cerrar ni con `q`.
async fn forward_input<S>(mut stream: S, tx: mpsc::Sender<AppEvent>)
where
    S: futures_util::Stream<Item = std::io::Result<Event>> + Unpin,
{
    loop {
        match stream.next().await {
            Some(Ok(Event::Key(key))) => {
                if tx.send(AppEvent::Key(key)).await.is_err() {
                    return;
                }
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                tracing::error!(error = %e, "no se pudo leer el teclado, se cierra la TUI");
                break;
            }
            None => {
                tracing::warn!("la terminal dejó de enviar eventos, se cierra la TUI");
                break;
            }
        }
    }
    let _ = tx.send(AppEvent::Shutdown).await;
}

fn spawn_tick_task(tx: mpsc::Sender<AppEvent>, tick_rate: Duration) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(tick_rate);
        loop {
            interval.tick().await;
            if tx.send(AppEvent::Tick).await.is_err() {
                break;
            }
        }
    });
}

/// SIGTERM, SIGHUP (se cerró la terminal) y un SIGINT enviado con `kill` no
/// llegan como KeyEvent de crossterm: sin este handler el proceso muere sin
/// restaurar la terminal.
fn spawn_signal_task(tx: mpsc::Sender<AppEvent>) {
    use tokio::signal::unix::{SignalKind, signal};
    tokio::spawn(async move {
        let (Ok(mut term), Ok(mut hup), Ok(mut int)) =
            (signal(SignalKind::terminate()), signal(SignalKind::hangup()), signal(SignalKind::interrupt()))
        else {
            return;
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = hup.recv() => {}
            _ = int.recv() => {}
        }
        let _ = tx.send(AppEvent::Shutdown).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[tokio::test]
    async fn sin_teclado_se_pide_salir() {
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        let events = vec![Ok(Event::Key(key)), Err(std::io::Error::other("tty")), Ok(Event::Key(key))];
        let (tx, mut rx) = mpsc::channel(8);
        forward_input(futures_util::stream::iter(events), tx).await;
        assert!(matches!(rx.recv().await, Some(AppEvent::Key(_))));
        assert!(matches!(rx.recv().await, Some(AppEvent::Shutdown)));
        assert!(rx.recv().await.is_none());

        let (tx, mut rx) = mpsc::channel(8);
        forward_input(futures_util::stream::iter(Vec::<std::io::Result<Event>>::new()), tx).await;
        assert!(matches!(rx.recv().await, Some(AppEvent::Shutdown)));
    }

    #[test]
    fn las_acciones_largas_no_usan_el_timeout_corto() {
        let launch = PendingAction::Launch {
            image: "images:debian/13".into(),
            name: "web01".into(),
            start: true,
            opts: lxc::LaunchOptions::default(),
        };
        assert_eq!(action_timeout(&launch, 10), lxc::LONG_OP_TIMEOUT_SECS);
        assert_eq!(action_timeout(&PendingAction::Stop("web01".into()), 10), lxc::SHUTDOWN_TIMEOUT_SECS);
        let mv = PendingAction::MoveToProject { old: "a".into(), new: "a".into(), project: "lab".into() };
        assert_eq!(action_timeout(&mv, 10), lxc::LONG_OP_TIMEOUT_SECS);
        assert_eq!(action_timeout(&PendingAction::DeleteProfile("p".into()), 10), 10);
        // Un timeout configurado mayor que el piso se respeta.
        assert_eq!(action_timeout(&PendingAction::Stop("web01".into()), 600), 600);
    }
}
