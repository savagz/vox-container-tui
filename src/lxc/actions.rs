use super::LaunchOptions;
use super::cli::{self, Cli, LxcError, Target};

/// Corre `<cli> <args>` con argumentos armados dinámicamente (`Vec<String>`).
async fn run_owned(target: &Target, args: &[String], timeout_secs: u64) -> Result<(), LxcError> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    cli::run_ok(target, &refs, timeout_secs).await
}

/// Argumentos de `lxc launch|init <imagen> <nombre> [opciones]`.
pub fn launch_args(verb: &str, image: &str, name: &str, opts: &LaunchOptions) -> Vec<String> {
    let mut args = vec![verb.to_string(), image.to_string(), name.to_string()];
    if opts.vm {
        args.push("--vm".to_string());
    }
    for profile in &opts.profiles {
        args.push("-p".to_string());
        args.push(profile.clone());
    }
    for (key, value) in &opts.config {
        args.push("-c".to_string());
        args.push(format!("{key}={value}"));
    }
    if let Some(size) = &opts.root_size {
        args.push("-d".to_string());
        args.push(format!("root,size={size}"));
    }
    args
}

/// Las rutas dentro de la instancia se mandan como `<inst><ruta>`: la ruta
/// tiene que empezar con `/` para que quede `inst/ruta`.
fn instance_path(name: &str, remote: &str) -> String {
    let remote = remote.trim();
    if remote.starts_with('/') { format!("{name}{remote}") } else { format!("{name}/{remote}") }
}

/// Argumentos de `lxc file push|pull`. `push` agrega `-p` para crear los
/// directorios intermedios del destino dentro de la instancia.
pub fn file_args(push: bool, name: &str, local: &str, remote: &str, recursive: bool) -> Vec<String> {
    let mut args = vec!["file".to_string(), if push { "push" } else { "pull" }.to_string()];
    if recursive {
        args.push("-r".to_string());
    }
    let remote = instance_path(name, remote);
    if push {
        args.push("-p".to_string());
        args.push(local.to_string());
        args.push(remote);
    } else {
        args.push(remote);
        args.push(local.to_string());
    }
    args
}

/// Argumentos de `lxc config device add <inst> <dev> <tipo> [clave=valor...]`.
pub fn device_add_args(name: &str, device: &str, kind: &str, pairs: &[(String, String)]) -> Vec<String> {
    let mut args: Vec<String> =
        ["config", "device", "add", name, device, kind].iter().map(|s| s.to_string()).collect();
    args.extend(pairs.iter().map(|(k, v)| format!("{k}={v}")));
    args
}

/// Argumentos de `lxc config device override <inst> <dev> clave=valor...`:
/// copia a la instancia un device heredado de un perfil (típicamente `eth0`
/// del perfil `default`) con las claves cambiadas, p. ej. una IP fija.
pub fn device_override_args(name: &str, device: &str, pairs: &[(String, String)]) -> Vec<String> {
    let mut args: Vec<String> =
        ["config", "device", "override", name, device].iter().map(|s| s.to_string()).collect();
    args.extend(pairs.iter().map(|(k, v)| format!("{k}={v}")));
    args
}

/// Referencia de un volumen de storage: los `custom` van sin prefijo (el tipo
/// por defecto), el resto como `<tipo>/<nombre>`.
pub fn volume_ref(kind: &str, name: &str) -> String {
    if kind.is_empty() || kind == "custom" { name.to_string() } else { format!("{kind}/{name}") }
}

pub async fn start(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["start", name], timeout_secs).await
}

pub async fn stop(target: &Target, name: &str, force: bool, timeout_secs: u64) -> Result<(), LxcError> {
    if force {
        cli::run_ok(target, &["stop", name, "--force"], timeout_secs).await
    } else {
        cli::run_ok(target, &["stop", name], timeout_secs).await
    }
}

pub async fn restart(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["restart", name], timeout_secs).await
}

/// Argumentos para reanudar una instancia `FROZEN`: LXD no tiene verbo
/// propio (se usa `start`), Incus sí documenta `resume`.
pub fn resume_args(cli_bin: Cli, name: &str) -> Vec<String> {
    let verb = match cli_bin {
        Cli::Incus => "resume",
        Cli::Lxc => "start",
    };
    vec![verb.to_string(), name.to_string()]
}

pub async fn resume(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    run_owned(target, &resume_args(target.cli, name), timeout_secs).await
}

/// Verbo para crear una instancia sin arrancarla: `lxc init` en LXD;
/// Incus lo renombró a `create` (su manpage no documenta `init`).
pub fn create_stopped_verb(cli_bin: Cli) -> &'static str {
    match cli_bin {
        Cli::Incus => "create",
        Cli::Lxc => "init",
    }
}

/// `lxc pause` congela; para reanudar ver `resume`.
pub async fn pause(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["pause", name], timeout_secs).await
}

pub async fn launch(
    target: &Target,
    image: &str,
    name: &str,
    opts: &LaunchOptions,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &launch_args("launch", image, name, opts), timeout_secs).await
}

/// Crea sin arrancar (`lxc init` / `incus create`) — útil cuando el usuario quiere setear límites
/// antes del primer boot.
pub async fn init_stopped(
    target: &Target,
    image: &str,
    name: &str,
    opts: &LaunchOptions,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &launch_args(create_stopped_verb(target.cli), image, name, opts), timeout_secs).await
}

/// Argumentos de `lxc copy|move <src> <dst> [--target-project <p>]`. El
/// `--project` global sólo fija el proyecto de origen.
pub fn transfer_args<'a>(verb: &'a str, src: &'a str, dst: &'a str, project: Option<&'a str>) -> Vec<&'a str> {
    let mut args = vec![verb, src, dst];
    if let Some(project) = project {
        args.extend(["--target-project", project]);
    }
    args
}

/// `project`: proyecto de destino, `None` = el mismo de la instancia.
pub async fn copy(
    target: &Target,
    src: &str,
    dst: &str,
    project: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    cli::run_ok(target, &transfer_args("copy", src, dst, project), timeout_secs).await
}

pub async fn move_to_project(
    target: &Target,
    src: &str,
    dst: &str,
    project: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    cli::run_ok(target, &transfer_args("move", src, dst, Some(project)), timeout_secs).await
}

/// `lxc move <old> <new>` — renombra la instancia (o la mueve de storage pool
/// si `new` trae `pool:nombre`, no usado hoy). Distinto de `copy`: no deja una
/// segunda instancia, la original deja de existir con ese nombre.
pub async fn rename(target: &Target, old: &str, new: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["move", old, new], timeout_secs).await
}

/// Trae una imagen del catálogo remoto (`lxc image copy <remote>:<ref> local:`)
/// al almacén local. `alias` es el alias que traía en el remote (si tenía uno);
/// se re-asigna igual en local para que quede utilizable por nombre, no sólo
/// por fingerprint.
pub async fn download_image(
    target: &Target,
    reference: &str,
    alias: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match alias {
        Some(alias) => {
            cli::run_ok(
                target,
                &["image", "copy", reference, "local:", "--alias", alias],
                timeout_secs,
            )
            .await
        }
        None => cli::run_ok(target, &["image", "copy", reference, "local:"], timeout_secs).await,
    }
}

/// Argumentos para crear un snapshot de instancia. LXD usa `snapshot <inst>
/// <snap>`; Incus convirtió `snapshot` en un grupo de subcomandos
/// (`create|delete|list|rename|restore|show`), así que hace falta `create`.
pub fn snapshot_create_args(cli_bin: Cli, name: &str, snap: &str) -> Vec<String> {
    let mut args = vec!["snapshot".to_string()];
    if cli_bin == Cli::Incus {
        args.push("create".to_string());
    }
    args.extend([name.to_string(), snap.to_string()]);
    args
}

/// Argumentos para restaurar un snapshot: `lxc restore` no existe en Incus,
/// donde es `incus snapshot restore`.
pub fn snapshot_restore_args(cli_bin: Cli, name: &str, snap: &str) -> Vec<String> {
    match cli_bin {
        Cli::Incus => vec!["snapshot".into(), "restore".into(), name.into(), snap.into()],
        Cli::Lxc => vec!["restore".into(), name.into(), snap.into()],
    }
}

/// Argumentos para borrar un snapshot: LXD acepta `delete <inst>/<snap>`;
/// Incus sólo documenta `snapshot delete <inst> <snap>`.
pub fn snapshot_delete_args(cli_bin: Cli, name: &str, snap: &str) -> Vec<String> {
    match cli_bin {
        Cli::Incus => vec!["snapshot".into(), "delete".into(), name.into(), snap.into()],
        Cli::Lxc => vec!["delete".into(), format!("{name}/{snap}")],
    }
}

/// Argumentos para snapshotear un volumen: igual que con las instancias,
/// Incus requiere el subcomando `create` dentro de `storage volume snapshot`.
pub fn volume_snapshot_args(cli_bin: Cli, pool: &str, volume: &str, snap: Option<&str>) -> Vec<String> {
    let mut args = vec!["storage".to_string(), "volume".to_string(), "snapshot".to_string()];
    if cli_bin == Cli::Incus {
        args.push("create".to_string());
    }
    args.extend([pool.to_string(), volume.to_string()]);
    if let Some(snap) = snap {
        args.push(snap.to_string());
    }
    args
}

pub async fn snapshot(
    target: &Target,
    name: &str,
    snap: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &snapshot_create_args(target.cli, name, snap), timeout_secs).await
}

pub async fn restore(
    target: &Target,
    name: &str,
    snap: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &snapshot_restore_args(target.cli, name, snap), timeout_secs).await
}

pub async fn delete_snapshot(
    target: &Target,
    name: &str,
    snap: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &snapshot_delete_args(target.cli, name, snap), timeout_secs).await
}

/// Borrado forzado: si la instancia está corriendo, LXD se niega sin `--force`.
/// El caller (`app.rs`) exige que el usuario tipee el nombre antes de llegar acá.
pub async fn delete_instance(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["delete", name, "--force"], timeout_secs).await
}

/// Redefine el alias de una imagen: si ya tenía un alias distinto lo borra
/// primero (LXD no permite dos alias iguales, ni "mover" uno con un comando
/// directo) y crea el nuevo apuntando al mismo fingerprint.
pub async fn set_image_alias(
    target: &Target,
    fingerprint: &str,
    old_alias: Option<&str>,
    new_alias: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    if let Some(old) = old_alias
        && old != new_alias
    {
        cli::run_ok(target, &["image", "alias", "delete", old], timeout_secs).await?;
    }
    cli::run_ok(
        target,
        &["image", "alias", "create", new_alias, fingerprint],
        timeout_secs,
    )
    .await
}

/// Borra una imagen local por fingerprint — no por alias, que puede quedar
/// ambiguo o duplicado; el caller (`app.rs`) resuelve el fingerprint antes de
/// llegar acá y exige que el usuario tipee el nombre para confirmar.
pub async fn delete_image(target: &Target, fingerprint: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["image", "delete", fingerprint], timeout_secs).await
}

pub async fn create_profile(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["profile", "create", name], timeout_secs).await
}

pub async fn delete_profile(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["profile", "delete", name], timeout_secs).await
}

/// `lxc profile assign <instance> <p1>,<p2>,...` reemplaza la lista completa de
/// perfiles de la instancia en un solo llamado — a diferencia de `add`/`remove`,
/// no hace falta diffear contra la lista actual.
pub async fn assign_profiles(
    target: &Target,
    name: &str,
    profiles: &[String],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    let joined = profiles.join(",");
    cli::run_ok(target, &["profile", "assign", name, &joined], timeout_secs).await
}

/// Línea YAML `description: "..."` con el texto escapado.
fn description_line(description: &str) -> String {
    let escaped = description.replace('\\', "\\\\").replace('"', "\\\"");
    format!("description: \"{escaped}\"")
}

/// La `description` de un perfil es un campo de metadata, no una config key: no
/// existe un `profile set <name> description=...`. La única vía es `profile
/// edit`, que sin tty lee el YAML completo de stdin — así que hay que traer el
/// YAML actual (`profile show`), parchear sólo la línea `description:` a mano
/// (evita sumar una dependencia de YAML sólo para esto) y devolverlo.
pub async fn set_profile_description(
    target: &Target,
    name: &str,
    description: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    let raw = cli::run(target, &["profile", "show", name], timeout_secs).await?;
    let yaml = String::from_utf8_lossy(&raw).into_owned();

    let new_line = description_line(description);

    let has_description_line = yaml.lines().any(|l| l.starts_with("description:"));
    let mut patched = if has_description_line {
        yaml.lines()
            .map(|l| if l.starts_with("description:") { new_line.as_str() } else { l })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        format!("{new_line}\n{yaml}")
    };
    patched.push('\n');

    cli::run_with_stdin(target, &["profile", "edit", name], patched.as_bytes(), timeout_secs).await?;
    Ok(())
}

/// Argumentos de `lxc project create <name> -c clave=valor...`.
pub fn project_create_args(name: &str, config: &[(String, String)]) -> Vec<String> {
    let mut args = vec!["project".to_string(), "create".to_string(), name.to_string()];
    for (key, value) in config {
        args.push("-c".to_string());
        args.push(format!("{key}={value}"));
    }
    args
}

/// La descripción va por stdin como YAML: el flag `--description` sólo existe
/// en Incus, y los dos clientes combinan el YAML con los `-c` si éste no trae
/// `config`.
pub async fn create_project(
    target: &Target,
    name: &str,
    description: Option<&str>,
    config: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    let args = project_create_args(name, config);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let yaml = description.map(description_line).unwrap_or_default();
    cli::run_with_stdin(target, &refs, yaml.as_bytes(), timeout_secs).await?;
    Ok(())
}

/// Un proyecto con perfiles propios nace con el perfil `default` vacío, y sin
/// disco raíz no se puede crear ninguna instancia en él. Sólo LXD acepta
/// `project create --storage/--network`: `profile device add` sirve en ambos.
/// `target` tiene que apuntar al proyecto nuevo.
pub async fn add_default_profile_devices(
    target: &Target,
    pool: Option<&str>,
    network: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    let add = ["profile", "device", "add", "default"];
    if let Some(pool) = pool {
        let pool = format!("pool={pool}");
        cli::run_ok(target, &[&add[..], &["root", "disk", "path=/", &pool]].concat(), timeout_secs).await?;
    }
    if let Some(network) = network {
        let network = format!("network={network}");
        cli::run_ok(target, &[&add[..], &["eth0", "nic", "name=eth0", &network]].concat(), timeout_secs).await?;
    }
    Ok(())
}

/// Argumentos de `lxc project set <name> <clave>=<valor>...`. Van todos los
/// pares juntos: el servidor valida la config completa (p. ej. `restricted`
/// depende de `features.profiles`), y de a uno podría rechazar un paso
/// intermedio.
pub fn project_set_args(name: &str, pairs: &[(String, String)]) -> Vec<String> {
    let mut args = vec!["project".to_string(), "set".to_string(), name.to_string()];
    args.extend(pairs.iter().map(|(key, value)| format!("{key}={value}")));
    args
}

pub async fn set_project_keys(
    target: &Target,
    name: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &project_set_args(name, pairs), timeout_secs).await
}

/// Nunca con `--force`, que borra también todo el contenido: sin él el
/// servidor sólo acepta proyectos vacíos.
pub async fn delete_project(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["project", "delete", name], timeout_secs).await
}

pub async fn set_limits(
    target: &Target,
    name: &str,
    cpu: Option<&str>,
    memory: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    if let Some(cpu) = cpu {
        let arg = format!("limits.cpu={cpu}");
        cli::run_ok(target, &["config", "set", name, &arg], timeout_secs).await?;
    }
    if let Some(memory) = memory {
        let arg = format!("limits.memory={memory}");
        cli::run_ok(target, &["config", "set", name, &arg], timeout_secs).await?;
    }
    Ok(())
}

/// `lxc config set <name> <key>=<value>` genérico — a diferencia de
/// `set_limits`, acepta cualquier clave de config (`boot.autostart`,
/// `security.nesting`, `environment.*`, etc.), no sólo límites de recursos.
/// Cada par se manda en un llamado separado: si uno falla a mitad de camino,
/// el error indica cuál, en vez de perderse en un solo comando con N flags.
pub async fn set_config_keys(
    target: &Target,
    name: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    for (key, value) in pairs {
        let arg = format!("{key}={value}");
        cli::run_ok(target, &["config", "set", name, &arg], timeout_secs).await?;
    }
    Ok(())
}

/// `lxc storage create <name> <driver> [source=<ruta>]`.
pub async fn create_pool(
    target: &Target,
    name: &str,
    driver: &str,
    source: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match source {
        Some(source) => {
            let arg = format!("source={source}");
            cli::run_ok(target, &["storage", "create", name, driver, &arg], timeout_secs).await
        }
        None => cli::run_ok(target, &["storage", "create", name, driver], timeout_secs).await,
    }
}

pub async fn delete_pool(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["storage", "delete", name], timeout_secs).await
}

/// `lxc storage volume create <pool> <name> [size=<size>]` — el tamaño es
/// opcional, si no se manda el pool usa su default.
pub async fn create_volume(
    target: &Target,
    pool: &str,
    name: &str,
    size: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match size {
        Some(size) => {
            let arg = format!("size={size}");
            cli::run_ok(target, &["storage", "volume", "create", pool, name, &arg], timeout_secs).await
        }
        None => cli::run_ok(target, &["storage", "volume", "create", pool, name], timeout_secs).await,
    }
}

pub async fn delete_volume(target: &Target, pool: &str, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["storage", "volume", "delete", pool, name], timeout_secs).await
}

/// `lxc storage volume attach <pool> <name> <instance> <name> <path>` — LXD
/// exige una ruta de montaje para volúmenes `custom` de tipo filesystem (el
/// default de `create_volume`); sin ella el daemon rechaza el device entero
/// ("Custom filesystem volumes require a path to be defined"). El nombre de
/// device se manda explícito (= nombre del volumen) porque, en cuanto se pasa
/// la ruta, LXD ya no lo infiere solo — `detach_volume` se apoya en ese mismo
/// nombre por default.
pub async fn attach_volume(
    target: &Target,
    pool: &str,
    name: &str,
    instance: &str,
    path: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    cli::run_ok(target, &["storage", "volume", "attach", pool, name, instance, name, path], timeout_secs).await
}

pub async fn detach_volume(
    target: &Target,
    pool: &str,
    name: &str,
    instance: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    cli::run_ok(target, &["storage", "volume", "detach", pool, name, instance], timeout_secs).await
}

/// Igual que `set_limits` pero sobre un perfil (`lxc profile set` en vez de
/// `lxc config set`) — todas las instancias que usan el perfil heredan el
/// límite, a diferencia de `set_limits` que sólo toca una instancia puntual.
pub async fn set_profile_limits(
    target: &Target,
    name: &str,
    cpu: Option<&str>,
    memory: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    if let Some(cpu) = cpu {
        let arg = format!("limits.cpu={cpu}");
        cli::run_ok(target, &["profile", "set", name, &arg], timeout_secs).await?;
    }
    if let Some(memory) = memory {
        let arg = format!("limits.memory={memory}");
        cli::run_ok(target, &["profile", "set", name, &arg], timeout_secs).await?;
    }
    Ok(())
}

/// `lxc storage volume set <pool> <name> <key>=<value>` genérico — igual
/// patrón que `set_config_keys` pero sobre un volumen.
pub async fn set_volume_config_keys(
    target: &Target,
    pool: &str,
    name: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    for (key, value) in pairs {
        let arg = format!("{key}={value}");
        cli::run_ok(target, &["storage", "volume", "set", pool, name, &arg], timeout_secs).await?;
    }
    Ok(())
}

pub async fn rename_volume(
    target: &Target,
    pool: &str,
    old: &str,
    new: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    cli::run_ok(target, &["storage", "volume", "rename", pool, old, new], timeout_secs).await
}

/// `lxc export <name> <ruta>` — backup completo (config + datos) a un
/// tarball. Puede tardar minutos en instancias grandes; el caller (`main.rs`)
/// usa un timeout más generoso, igual que `download_image`.
pub async fn export_instance(
    target: &Target,
    name: &str,
    path: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    // `lxc export` no crea el directorio destino solo — el default sugerido
    // (`App::open_new...Export`, en realidad `on_containers_action`) apunta a
    // `lxc::backups_dir()`, que puede no existir todavía en el primer uso. Si
    // el usuario tipeó una ruta a mano el `create_dir_all` es un no-op sobre
    // un directorio que ya existe (o falla silencioso y deja que el `export`
    // reporte el error real).
    if let Some(parent) = std::path::Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        // Síncrono a propósito: `tokio` acá no trae el feature `fs`, y
        // crear un directorio es un `mkdir` local, no una syscall que valga
        // la pena async-ificar para un llamado que pasa una vez por export.
        let _ = std::fs::create_dir_all(parent);
    }
    cli::run_ok(target, &["export", name, path], timeout_secs).await
}

/// `lxc import <ruta>` — crea una instancia nueva a partir de un backup
/// (`export_instance`). El nombre de la instancia resultante viene del backup
/// mismo (metadata guardada al exportar), no se puede elegir acá.
pub async fn import_backup(target: &Target, path: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["import", path], timeout_secs).await
}

/// `lxc network create <name> [<key>=<value>...]`.
pub async fn create_network(
    target: &Target,
    name: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    let mut args = vec!["network".to_string(), "create".to_string(), name.to_string()];
    args.extend(pairs.iter().map(|(k, v)| format!("{k}={v}")));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    cli::run_ok(target, &args, timeout_secs).await
}

/// `lxc network attach <network> <instance> [<device>]` — sin nombre de
/// device explícito, LXD/Incus usan el nombre de la red.
pub async fn attach_network(
    target: &Target,
    network: &str,
    instance: &str,
    device: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match device {
        Some(device) => {
            cli::run_ok(target, &["network", "attach", network, instance, device], timeout_secs).await
        }
        None => cli::run_ok(target, &["network", "attach", network, instance], timeout_secs).await,
    }
}

/// `lxc network detach <network> <instance> [<device>]` — inverso de
/// `attach_network`.
pub async fn detach_network(
    target: &Target,
    network: &str,
    instance: &str,
    device: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match device {
        Some(device) => {
            cli::run_ok(target, &["network", "detach", network, instance, device], timeout_secs).await
        }
        None => cli::run_ok(target, &["network", "detach", network, instance], timeout_secs).await,
    }
}

/// `lxc config device override <inst> <dev> clave=valor...`.
pub async fn override_device(
    target: &Target,
    name: &str,
    device: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &device_override_args(name, device, pairs), timeout_secs).await
}

/// `lxc config unset <name> <clave>` por cada clave — quita el valor
/// explícito de la instancia y vuelve a regir el del perfil (o el default).
pub async fn unset_config_keys(
    target: &Target,
    name: &str,
    keys: &[String],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    for key in keys {
        cli::run_ok(target, &["config", "unset", name, key], timeout_secs).await?;
    }
    Ok(())
}

/// `lxc file push|pull` — copia archivos o carpetas (`-r`) entre el host y la
/// instancia. Puede tardar con árboles grandes; el caller usa el timeout largo.
pub async fn transfer_file(
    target: &Target,
    push: bool,
    name: &str,
    local: &str,
    remote: &str,
    recursive: bool,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &file_args(push, name, local, remote, recursive), timeout_secs).await
}

/// `lxc config device add <inst> <dev> <tipo> [clave=valor...]` — `proxy`
/// (publicar un puerto), `disk` (montar una carpeta del host), etc.
pub async fn add_device(
    target: &Target,
    name: &str,
    device: &str,
    kind: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &device_add_args(name, device, kind, pairs), timeout_secs).await
}

/// `lxc config device remove <inst> <dev>`.
pub async fn remove_device(target: &Target, name: &str, device: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["config", "device", "remove", name, device], timeout_secs).await
}

/// `lxc network delete <name>`.
pub async fn delete_network(target: &Target, name: &str, timeout_secs: u64) -> Result<(), LxcError> {
    cli::run_ok(target, &["network", "delete", name], timeout_secs).await
}

/// `lxc network set <name> <clave>=<valor>` por cada par.
pub async fn set_network_keys(
    target: &Target,
    name: &str,
    pairs: &[(String, String)],
    timeout_secs: u64,
) -> Result<(), LxcError> {
    for (key, value) in pairs {
        let arg = format!("{key}={value}");
        cli::run_ok(target, &["network", "set", name, &arg], timeout_secs).await?;
    }
    Ok(())
}

/// `lxc publish <instancia> [--alias <alias>]` — convierte la instancia en una
/// imagen local. LXD exige que esté detenida (o `--force`, que la apaga sola:
/// no se manda a propósito).
pub async fn publish_instance(
    target: &Target,
    name: &str,
    alias: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match alias {
        Some(alias) => cli::run_ok(target, &["publish", name, "--alias", alias], timeout_secs).await,
        None => cli::run_ok(target, &["publish", name], timeout_secs).await,
    }
}

/// `lxc image export <imagen> <directorio>` — guarda la imagen como tarball(s)
/// dentro del directorio, que se crea si no existe.
pub async fn export_image(target: &Target, image: &str, dir: &str, timeout_secs: u64) -> Result<(), LxcError> {
    let _ = std::fs::create_dir_all(dir);
    cli::run_ok(target, &["image", "export", image, dir], timeout_secs).await
}

/// `lxc image import <archivo> [--alias <alias>]`.
pub async fn import_image(
    target: &Target,
    path: &str,
    alias: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    match alias {
        Some(alias) => cli::run_ok(target, &["image", "import", path, "--alias", alias], timeout_secs).await,
        None => cli::run_ok(target, &["image", "import", path], timeout_secs).await,
    }
}

/// `lxc storage volume snapshot <pool> <volumen> [<snapshot>]` (en Incus,
/// `storage volume snapshot create ...`).
pub async fn snapshot_volume(
    target: &Target,
    pool: &str,
    volume: &str,
    snap: Option<&str>,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    run_owned(target, &volume_snapshot_args(target.cli, pool, volume, snap), timeout_secs).await
}

/// `lxc storage volume move <pool>/<volumen> <pool-destino>/<volumen>`.
pub async fn move_volume(
    target: &Target,
    pool: &str,
    volume: &str,
    dest_pool: &str,
    timeout_secs: u64,
) -> Result<(), LxcError> {
    let src = format!("{pool}/{volume}");
    let dst = format!("{dest_pool}/{volume}");
    cli::run_ok(target, &["storage", "volume", "move", &src, &dst], timeout_secs).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn launch_sin_opciones_es_el_comando_historico() {
        assert_eq!(launch_args("launch", "ubuntu:24.04", "web01", &LaunchOptions::default()), v(&["launch", "ubuntu:24.04", "web01"]));
    }

    #[test]
    fn launch_con_todas_las_opciones() {
        let opts = LaunchOptions {
            vm: true,
            profiles: v(&["default", "webserver"]),
            config: vec![("limits.cpu".into(), "2".into()), ("limits.memory".into(), "4GiB".into())],
            root_size: Some("30GiB".into()),
        };
        assert_eq!(
            launch_args("init", "images:debian/13", "vm01", &opts),
            v(&[
                "init", "images:debian/13", "vm01", "--vm", "-p", "default", "-p", "webserver", "-c", "limits.cpu=2",
                "-c", "limits.memory=4GiB", "-d", "root,size=30GiB",
            ])
        );
    }

    #[test]
    fn file_push_crea_directorios_y_normaliza_la_ruta() {
        assert_eq!(
            file_args(true, "web01", "./app", "root/", true),
            v(&["file", "push", "-r", "-p", "./app", "web01/root/"])
        );
        assert_eq!(
            file_args(true, "web01", "a.txt", "/root/a.txt", false),
            v(&["file", "push", "-p", "a.txt", "web01/root/a.txt"])
        );
    }

    #[test]
    fn file_pull_invierte_origen_y_destino() {
        assert_eq!(
            file_args(false, "web01", ".", "/etc/hostname", false),
            v(&["file", "pull", "web01/etc/hostname", "."])
        );
    }

    #[test]
    fn device_add_arma_clave_valor() {
        let pairs = vec![
            ("listen".to_string(), "tcp:0.0.0.0:8080".to_string()),
            ("connect".to_string(), "tcp:127.0.0.1:80".to_string()),
        ];
        assert_eq!(
            device_add_args("web01", "nginx-proxy", "proxy", &pairs),
            v(&["config", "device", "add", "web01", "nginx-proxy", "proxy", "listen=tcp:0.0.0.0:8080", "connect=tcp:127.0.0.1:80"])
        );
    }

    #[test]
    fn volume_ref_solo_prefija_los_que_no_son_custom() {
        assert_eq!(volume_ref("custom", "datos"), "datos");
        assert_eq!(volume_ref("", "datos"), "datos");
        assert_eq!(volume_ref("container", "web01"), "container/web01");
    }

    #[test]
    fn snapshots_usan_la_sintaxis_de_cada_backend() {
        assert_eq!(snapshot_create_args(Cli::Lxc, "web01", "s1"), v(&["snapshot", "web01", "s1"]));
        assert_eq!(snapshot_create_args(Cli::Incus, "web01", "s1"), v(&["snapshot", "create", "web01", "s1"]));
        assert_eq!(snapshot_restore_args(Cli::Lxc, "web01", "s1"), v(&["restore", "web01", "s1"]));
        assert_eq!(snapshot_restore_args(Cli::Incus, "web01", "s1"), v(&["snapshot", "restore", "web01", "s1"]));
        assert_eq!(snapshot_delete_args(Cli::Lxc, "web01", "s1"), v(&["delete", "web01/s1"]));
        assert_eq!(snapshot_delete_args(Cli::Incus, "web01", "s1"), v(&["snapshot", "delete", "web01", "s1"]));
    }

    #[test]
    fn snapshot_de_volumen_usa_la_sintaxis_de_cada_backend() {
        assert_eq!(
            volume_snapshot_args(Cli::Lxc, "default", "datos", Some("s1")),
            v(&["storage", "volume", "snapshot", "default", "datos", "s1"])
        );
        assert_eq!(
            volume_snapshot_args(Cli::Incus, "default", "datos", None),
            v(&["storage", "volume", "snapshot", "create", "default", "datos"])
        );
    }

    #[test]
    fn proyecto_crear_y_configurar_mandan_todo_en_un_comando() {
        let pairs = [("features.images".to_string(), "true".to_string()), ("restricted".to_string(), "false".to_string())];
        assert_eq!(
            project_create_args("lab", &pairs),
            v(&["project", "create", "lab", "-c", "features.images=true", "-c", "restricted=false"])
        );
        assert_eq!(project_set_args("lab", &pairs), v(&["project", "set", "lab", "features.images=true", "restricted=false"]));
        assert_eq!(description_line(r#"a "b" \c"#), r#"description: "a \"b\" \\c""#);
    }

    #[test]
    fn copiar_y_mover_fijan_el_proyecto_de_destino_aparte_del_de_origen() {
        assert_eq!(transfer_args("copy", "web", "web2", None), ["copy", "web", "web2"]);
        let target = Target { cli: Cli::Lxc, project: Some("lab".into()) };
        assert_eq!(
            target.args(&transfer_args("move", "web", "web", Some("default"))),
            ["--project", "lab", "move", "web", "web", "--target-project", "default"]
        );
    }

    #[test]
    fn device_override_arma_clave_valor() {
        let pairs = vec![("ipv4.address".to_string(), "10.0.0.10".to_string())];
        assert_eq!(
            device_override_args("voxpbx-01", "eth0", &pairs),
            v(&["config", "device", "override", "voxpbx-01", "eth0", "ipv4.address=10.0.0.10"])
        );
    }

    #[test]
    fn crear_detenida_y_reanudar_usan_el_verbo_de_cada_backend() {
        assert_eq!(create_stopped_verb(Cli::Lxc), "init");
        assert_eq!(create_stopped_verb(Cli::Incus), "create");
        assert_eq!(resume_args(Cli::Lxc, "web01"), v(&["start", "web01"]));
        assert_eq!(resume_args(Cli::Incus, "web01"), v(&["resume", "web01"]));
    }
}
