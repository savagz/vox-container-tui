use super::cli::{self, LxcError, Target};
use super::{
    CatalogImage, ImageInfo, Instance, Inventory, NetworkInfo, ProfileInfo, ProjectInfo, RawInstance,
    RawStorageVolume, ServerInfo, StoragePool, VolumeEntry,
};

pub async fn server_info(target: &Target, timeout_secs: u64) -> Result<ServerInfo, LxcError> {
    cli::run_json(target, &["query", "/1.0"], timeout_secs).await
}

pub async fn list_instances(target: &Target, timeout_secs: u64) -> Result<Vec<Instance>, LxcError> {
    let raw: Vec<RawInstance> =
        cli::run_json(target, &["list", "--format", "json"], timeout_secs).await?;
    Ok(raw.into_iter().map(Instance::from).collect())
}

pub async fn list_networks(target: &Target, timeout_secs: u64) -> Result<Vec<NetworkInfo>, LxcError> {
    cli::run_json(target, &["network", "list", "--format", "json"], timeout_secs).await
}

pub async fn list_images(target: &Target, timeout_secs: u64) -> Result<Vec<ImageInfo>, LxcError> {
    cli::run_json(target, &["image", "list", "--format", "json"], timeout_secs).await
}

/// Catálogo de un remote (`lxc image list <remote>: --format json`) — bajo
/// demanda desde el modal de descarga de IMAGES, nunca por el poller: es una
/// llamada de red al remote, no una lectura local del daemon.
pub async fn list_remote_images(
    target: &Target,
    remote: &str,
    timeout_secs: u64,
) -> Result<Vec<ImageInfo>, LxcError> {
    let source = format!("{remote}:");
    cli::run_json(target, &["image", "list", &source, "--format", "json"], timeout_secs).await
}

/// Junta el catálogo de todos los `remotes` (`DOWNLOAD_REMOTES`) en una sola
/// lista. Un remote caído no tira a los demás: sólo se propaga error si
/// *ninguno* respondió — con al menos un remote vivo, el catálogo se arma con
/// lo que sí llegó.
pub async fn list_remote_catalog(
    target: &Target,
    remotes: &[&'static str],
    timeout_secs: u64,
) -> Result<Vec<CatalogImage>, LxcError> {
    let mut catalog = Vec::new();
    let mut last_err = None;
    for remote in remotes {
        match list_remote_images(target, remote, timeout_secs).await {
            Ok(images) => {
                catalog.extend(images.into_iter().map(|image| CatalogImage { remote, image }))
            }
            Err(e) => last_err = Some(e),
        }
    }
    if catalog.is_empty()
        && let Some(e) = last_err
    {
        return Err(e);
    }
    Ok(catalog)
}

pub async fn list_storage_pools(
    target: &Target,
    timeout_secs: u64,
) -> Result<Vec<StoragePool>, LxcError> {
    cli::run_json(target, &["storage", "list", "--format", "json"], timeout_secs).await
}

pub async fn list_profiles(target: &Target, timeout_secs: u64) -> Result<Vec<ProfileInfo>, LxcError> {
    cli::run_json(target, &["profile", "list", "--format", "json"], timeout_secs).await
}

pub async fn list_projects(target: &Target, timeout_secs: u64) -> Result<Vec<ProjectInfo>, LxcError> {
    cli::run_json(target, &["project", "list", "--format", "json"], timeout_secs).await
}

/// Proyecto actual del cliente. El JSON no lo indica y `project get-current`
/// no existe en versiones anteriores: se lee la marca que el listado agrega al
/// nombre.
pub async fn current_project(target: &Target, timeout_secs: u64) -> Result<Option<String>, LxcError> {
    let raw = cli::run(target, &["project", "list", "--format", "csv"], timeout_secs).await?;
    Ok(parse_current_project(&String::from_utf8_lossy(&raw)))
}

/// `default (current),YES,...` → `default`. La marca depende del idioma del
/// cliente, pero un nombre de proyecto no puede llevar espacios: alcanza con
/// buscar ` (`.
fn parse_current_project(csv: &str) -> Option<String> {
    csv.lines()
        .filter_map(|line| line.split(',').next())
        .find_map(|name| name.split_once(" (").map(|(name, _)| name.to_string()))
}

/// `lxc project show <name>` — config del proyecto (popup de `i` en el selector).
pub async fn project_show(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["project", "show", name], timeout_secs).await
}

/// `lxc project info <name>` — límites del proyecto y cuánto lleva usado.
pub async fn project_info(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["project", "info", name], timeout_secs).await
}

/// `lxc storage show <pool>` — YAML de config del pool (driver, source,
/// config) para el popup de la pestaña STORAGE (tecla `i`).
pub async fn storage_show(target: &Target, pool: &str, timeout_secs: u64) -> Result<String, LxcError> {
    let raw = cli::run(target, &["storage", "show", pool], timeout_secs).await?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// `lxc storage info <pool>` — uso de espacio del pool, la otra mitad del
/// popup de `i` junto con `storage_show` y `list_storage_volumes`.
pub async fn storage_pool_info(target: &Target, pool: &str, timeout_secs: u64) -> Result<String, LxcError> {
    let raw = cli::run(target, &["storage", "info", pool], timeout_secs).await?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// `lxc storage volume list <pool> --format json` — volúmenes de un pool
/// puntual; LXD/Incus no tienen un comando que liste los de todos los pools
/// juntos, hay que pedirlos pool por pool (`list_all_volumes`).
pub async fn list_storage_volumes(
    target: &Target,
    pool: &str,
    timeout_secs: u64,
) -> Result<Vec<RawStorageVolume>, LxcError> {
    cli::run_json(target, &["storage", "volume", "list", pool, "--format", "json"], timeout_secs).await
}

/// Junta los volúmenes de todos los `pools` en una sola lista, etiquetados con
/// su pool de origen — mismo criterio de tolerancia que `list_remote_catalog`:
/// un pool que falla no tira a los demás, el error (si lo hubo) se devuelve
/// aparte para que el caller decida si banderearlo sin vaciar lo que sí llegó.
pub async fn list_all_volumes(
    target: &Target,
    pools: &[StoragePool],
    timeout_secs: u64,
) -> (Vec<VolumeEntry>, Option<LxcError>) {
    let mut volumes = Vec::new();
    let mut last_err = None;
    for pool in pools {
        match list_storage_volumes(target, &pool.name, timeout_secs).await {
            Ok(raw) => volumes.extend(raw.into_iter().map(|v| VolumeEntry {
                pool: pool.name.clone(),
                name: v.name,
                kind: v.kind,
                content_type: v.content_type,
                used_by: v.used_by,
            })),
            Err(e) => last_err = Some(e),
        }
    }
    (volumes, last_err)
}

/// `lxc info <name> --show-log` — log de arranque del contenedor (consola inicial,
/// systemd, etc.), distinto del log de la propia TUI.
pub async fn instance_log(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    let raw = cli::run(target, &["info", name, "--show-log"], timeout_secs).await?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// `lxc info <name>` — estado detallado de la instancia (IPs, procesos, recursos,
/// snapshots) para el popup de la pestaña CONTAINERS, distinto de `instance_log`
/// (que sólo trae `--show-log`, la consola de arranque).
pub async fn instance_info(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    let raw = cli::run(target, &["info", name], timeout_secs).await?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// `lxc config show <name> --expanded` — YAML de la config efectiva de la
/// instancia: la propia más lo heredado de los perfiles (devices, límites,
/// etc.), la otra mitad del popup de `i` junto con `instance_info`. Sin
/// `--expanded` los devices y límites que vienen de un perfil no aparecen.
pub async fn instance_config_show(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["config", "show", name, "--expanded"], timeout_secs).await
}

/// Corre un comando y devuelve su stdout como texto, para los popups de sólo
/// lectura.
async fn text(target: &Target, args: &[&str], timeout_secs: u64) -> Result<String, LxcError> {
    let raw = cli::run(target, args, timeout_secs).await?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// `lxc network show <name>` — config de la red (popup de `i` en NETWORK).
pub async fn network_show(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["network", "show", name], timeout_secs).await
}

/// `lxc network list-leases <name>` — concesiones DHCP de la red. Sólo existe
/// en redes gestionadas con DHCP propio; en las demás el comando falla y el
/// popup muestra el error en su sección.
pub async fn network_leases(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["network", "list-leases", name], timeout_secs).await
}

/// `lxc image info <fingerprint>` — detalle de una imagen local.
pub async fn image_info(target: &Target, fingerprint: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["image", "info", fingerprint], timeout_secs).await
}

/// `lxc storage volume show <pool> <volumen>` — config de un volumen.
pub async fn volume_show(target: &Target, pool: &str, volume: &str, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["storage", "volume", "show", pool, volume], timeout_secs).await
}

/// `lxc operation list` — operaciones en curso del daemon.
pub async fn operation_list(target: &Target, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["operation", "list"], timeout_secs).await
}

/// `lxc warning list` — advertencias que el daemon tiene registradas.
pub async fn warning_list(target: &Target, timeout_secs: u64) -> Result<String, LxcError> {
    text(target, &["warning", "list"], timeout_secs).await
}

/// `lxc profile show <name>` — YAML completo del perfil (config, devices,
/// descripción) para el popup de la pestaña PROFILES (tecla `i`).
pub async fn profile_show(target: &Target, name: &str, timeout_secs: u64) -> Result<String, LxcError> {
    let raw = cli::run(target, &["profile", "show", name], timeout_secs).await?;
    Ok(String::from_utf8_lossy(&raw).to_string())
}

/// Las cuatro lecturas de baja frecuencia combinadas: si alguna falla se reporta
/// el primer error y se dejan las demás en blanco antes que tirar todo el poll.
pub async fn inventory(target: &Target, timeout_secs: u64) -> (Inventory, Option<LxcError>) {
    let mut inventory = Inventory::default();
    let mut first_error = None;

    match server_info(target, timeout_secs).await {
        Ok(s) => inventory.server = Some(s),
        Err(e) => { first_error.get_or_insert(e); }
    }
    match list_networks(target, timeout_secs).await {
        Ok(n) => inventory.networks = n,
        Err(e) => { first_error.get_or_insert(e); }
    }
    match list_images(target, timeout_secs).await {
        Ok(i) => inventory.images = i,
        Err(e) => { first_error.get_or_insert(e); }
    }
    match list_storage_pools(target, timeout_secs).await {
        Ok(pools) => {
            let (volumes, vol_err) = list_all_volumes(target, &pools, timeout_secs).await;
            inventory.pools = pools;
            inventory.volumes = volumes;
            if let Some(e) = vol_err {
                first_error.get_or_insert(e);
            }
        }
        Err(e) => { first_error.get_or_insert(e); }
    }
    match list_profiles(target, timeout_secs).await {
        Ok(p) => inventory.profiles = p,
        Err(e) => { first_error.get_or_insert(e); }
    }

    // Un servidor sin proyectos o un certificado restringido no son un fallo
    // del daemon: la TUI sigue como si no hubiera proyectos que elegir.
    let (projects, current) =
        tokio::join!(list_projects(target, timeout_secs), current_project(target, timeout_secs));
    match projects {
        Ok(p) => inventory.projects = p,
        Err(e) => tracing::warn!(error = %e, "no se pudieron listar los proyectos"),
    }
    inventory.current_project = current.ok().flatten();

    (inventory, first_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconoce_el_proyecto_actual_en_cualquier_idioma() {
        let csv = "audara-lab,YES,YES,YES,YES,NO,NO,,18\ndefault (current),YES,YES,YES,YES,YES,YES,Default LXD project,30\n";
        assert_eq!(parse_current_project(csv).as_deref(), Some("default"));
        assert_eq!(parse_current_project("lab (actual),YES\n").as_deref(), Some("lab"));
        assert_eq!(parse_current_project("lab,YES,\"nota (vieja)\"\n"), None);
    }
}
