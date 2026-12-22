use ratatui::{
    Frame,
    layout::Rect,
    text::{Line, Span},
    widgets::{Clear, Paragraph, Wrap},
};

use crate::app::App;
use crate::i18n::{self, Key, Lang};
use crate::lxc::cli::Cli;
use crate::theme::Theme;

use super::panel;

/// Una fila de la referencia: el comando (sin el binario delante) en cada
/// backend, el atajo de la TUI que lo corre (si hay) y una descripción corta
/// en ambos idiomas. `None` en un backend = el comando no existe ahí.
///
/// Las descripciones viven acá y no en `i18n::Key`: son ~70 textos de
/// referencia que sólo usa este modal, y tenerlos junto al comando que
/// describen evita que se desincronicen.
struct Cmd {
    lxc: Option<&'static str>,
    incus: Option<&'static str>,
    key: &'static str,
    es: &'static str,
    en: &'static str,
}

enum Entry {
    Section(Key),
    Cmd(Cmd),
}

/// Mismo comando en LXD e Incus.
fn both(cmd: &'static str, key: &'static str, es: &'static str, en: &'static str) -> Entry {
    Entry::Cmd(Cmd { lxc: Some(cmd), incus: Some(cmd), key, es, en })
}

/// La sintaxis difiere entre backends (o el comando sólo existe en uno).
fn split(
    lxc: Option<&'static str>,
    incus: Option<&'static str>,
    key: &'static str,
    es: &'static str,
    en: &'static str,
) -> Entry {
    Entry::Cmd(Cmd { lxc, incus, key, es, en })
}

/// Sintaxis verificada contra los manpages oficiales de LXD
/// (canonical.com/lxd/docs) e Incus (linuxcontainers.org/incus/docs).
fn entries() -> Vec<Entry> {
    use Entry::Section;
    vec![
        Section(Key::HelpSectionContainers),
        both("list [--format json]", "", "lista instancias con su estado", "lists instances with their state"),
        both(
            "launch <imagen> <nombre> [--vm] [-p <perfil>] [-c k=v] [-d root,size=N]",
            "N",
            "crea y arranca una instancia",
            "creates and starts an instance",
        ),
        split(
            Some("init <imagen> <nombre>"),
            Some("create <imagen> <nombre>"),
            "N",
            "crea una instancia sin arrancarla",
            "creates an instance without starting it",
        ),
        both("start <inst>", "S", "arranca la instancia", "starts the instance"),
        both("stop <inst>", "X", "apagado limpio", "clean shutdown"),
        both("stop <inst> --force", "⇧X", "corta sin apagado limpio", "kills without a clean shutdown"),
        both("restart <inst>", "⇧R", "reinicia", "restarts"),
        both("pause <inst>", "P", "congela la instancia (FROZEN)", "freezes the instance (FROZEN)"),
        split(Some("start <inst>"), Some("resume <inst>"), "P", "reanuda una instancia congelada", "resumes a frozen instance"),
        both("copy <origen> <destino>", "D", "clona la instancia", "clones the instance"),
        both("move <inst> <nuevo-nombre>", "M", "renombra (o mueve de pool/host)", "renames (or moves to another pool/host)"),
        both("delete <inst> --force", "Supr", "borra la instancia y su disco", "deletes the instance and its disk"),
        both("info <inst> [--show-log]", "I / V", "estado detallado / log de arranque", "detailed state / boot log"),
        both("exec <inst> -- <comando>", "E", "ejecuta un comando dentro (sh para una shell)", "runs a command inside (sh for a shell)"),
        both("console <inst> [-t <tipo>]", "", "consola serie o VGA, útil en VMs sin red", "serial or VGA console, useful for VMs without network"),
        both(
            "file push [-r] [-p] <local> <inst>/<ruta>",
            "F",
            "sube archivos (-p crea directorios)",
            "uploads files (-p creates directories)",
        ),
        both("file pull [-r] <inst>/<ruta> <local>", "F", "descarga archivos", "downloads files"),
        both("export <inst> <archivo.tar.gz>", "⇧E", "backup completo a un tarball", "full backup to a tarball"),
        both("import <archivo.tar.gz>", "⇧I", "crea una instancia desde un backup", "creates an instance from a backup"),
        both("publish <inst> [--alias <alias>]", "⇧B", "convierte la instancia en imagen local", "turns the instance into a local image"),
        both(
            "rebuild <imagen> <inst> [--force]",
            "",
            "reinstala desde una imagen conservando la config",
            "reinstalls from an image keeping the config",
        ),
        Section(Key::HelpSectionSnapshots),
        split(
            Some("snapshot <inst> [<snap>]"),
            Some("snapshot create <inst> [<snap>]"),
            "⇧S",
            "crea un snapshot",
            "creates a snapshot",
        ),
        split(
            Some("restore <inst> <snap>"),
            Some("snapshot restore <inst> <snap>"),
            "⇧R",
            "vuelve la instancia al snapshot",
            "rolls the instance back to the snapshot",
        ),
        split(
            Some("delete <inst>/<snap>"),
            Some("snapshot delete <inst> <snap>"),
            "Supr",
            "borra un snapshot",
            "deletes a snapshot",
        ),
        split(Some("info <inst>"), Some("snapshot list <inst>"), "5", "lista los snapshots", "lists the snapshots"),
        Section(Key::DocsSectionConfig),
        both("config show <inst> --expanded", "I", "config efectiva (propia + perfiles)", "effective config (own + profiles)"),
        both("config set <inst> <clave>=<valor>", "O / L", "fija una clave (limits.*, boot.*, ...)", "sets a key (limits.*, boot.*, ...)"),
        both("config unset <inst> <clave>", "⇧U", "vuelve al valor del perfil", "falls back to the profile value"),
        both("config edit <inst>", "", "edita el YAML completo en $EDITOR", "edits the full YAML in $EDITOR"),
        both("config device add <inst> <dev> <tipo> k=v...", "T", "agrega un device (proxy, disk, nic...)", "adds a device (proxy, disk, nic...)"),
        both(
            "config device override <inst> <dev> k=v...",
            "T",
            "sobrescribe un device heredado (ej. IP fija en eth0)",
            "overrides an inherited device (e.g. static IP on eth0)",
        ),
        both("config device remove <inst> <dev>", "T", "quita un device", "removes a device"),
        both("profile assign <inst> <p1>,<p2>", "⇧P", "reemplaza la lista de perfiles", "replaces the profile list"),
        Section(Key::HelpSectionImages),
        both("image list [<remote>:]", "W", "imágenes locales o de un catálogo remoto", "local images or a remote catalog"),
        both("image copy <remote>:<img> local: [--alias <a>]", "W", "descarga una imagen", "downloads an image"),
        both("image alias create <alias> <fingerprint>", "A", "crea un alias", "creates an alias"),
        both("image alias delete <alias>", "A", "borra un alias", "deletes an alias"),
        both("image info <img>", "I", "detalle de la imagen", "image details"),
        both("image export <img> <dir>", "⇧E", "guarda la imagen como tarball", "saves the image as a tarball"),
        both("image import <archivo> [--alias <a>]", "⇧I", "importa una imagen", "imports an image"),
        both("image refresh <img>", "", "actualiza la imagen desde su origen", "refreshes the image from its source"),
        both("image delete <fingerprint>", "Supr", "borra la imagen local", "deletes the local image"),
        Section(Key::HelpSectionProfiles),
        both("profile list / profile show <p>", "I", "lista / muestra el YAML", "lists / shows the YAML"),
        both("profile create <p>", "N", "crea un perfil vacío", "creates an empty profile"),
        both("profile set <p> <clave>=<valor>", "L", "fija una clave del perfil", "sets a profile key"),
        both("profile set <p> description=<txt> --property", "⇧D", "cambia la descripción", "changes the description"),
        both("profile device add <p> <dev> <tipo> k=v...", "", "agrega un device al perfil", "adds a device to the profile"),
        both("profile delete <p>", "Supr", "borra el perfil", "deletes the profile"),
        Section(Key::HelpSectionNetwork),
        both("network list / network show <red>", "I", "lista / muestra la config", "lists / shows the config"),
        both("network create <red> [k=v...]", "N", "crea una red gestionada", "creates a managed network"),
        both("network set <red> <clave>=<valor>", "O", "fija una clave", "sets a key"),
        both("network attach <red> <inst> [<dev>]", "B", "conecta la instancia a la red", "connects the instance to the network"),
        both("network detach <red> <inst> [<dev>]", "U", "desconecta la instancia", "disconnects the instance"),
        both("network list-leases <red>", "I", "concesiones DHCP", "DHCP leases"),
        both("network delete <red>", "Supr", "borra la red", "deletes the network"),
        Section(Key::HelpSectionStorage),
        both("storage list / show <pool> / info <pool>", "I", "pools, config y uso", "pools, config and usage"),
        both("storage create <pool> <driver> [source=...]", "N", "crea un pool", "creates a pool"),
        both("storage delete <pool>", "Supr", "borra un pool", "deletes a pool"),
        both("storage volume create <pool> <vol> [size=N]", "N", "crea un volumen custom", "creates a custom volume"),
        both(
            "storage volume attach <pool> <vol> <inst> <dev> <ruta>",
            "B",
            "monta el volumen en la instancia",
            "mounts the volume in the instance",
        ),
        both("storage volume detach <pool> <vol> <inst>", "U", "desmonta el volumen", "unmounts the volume"),
        both("storage volume set <pool> <vol> k=v", "O", "fija una clave del volumen", "sets a volume key"),
        both("storage volume rename <pool> <vol> <nuevo>", "M", "renombra el volumen", "renames the volume"),
        split(
            Some("storage volume snapshot <pool> <vol> [<snap>]"),
            Some("storage volume snapshot create <pool> <vol> [<snap>]"),
            "⇧S",
            "snapshot del volumen",
            "volume snapshot",
        ),
        split(
            Some("storage volume restore <pool> <vol> <snap>"),
            Some("storage volume snapshot restore <pool> <vol> <snap>"),
            "",
            "restaura un snapshot del volumen",
            "restores a volume snapshot",
        ),
        split(
            Some("storage volume delete <pool> <vol>/<snap>"),
            Some("storage volume snapshot delete <pool> <vol> <snap>"),
            "",
            "borra un snapshot del volumen",
            "deletes a volume snapshot",
        ),
        both("storage volume move <pool>/<vol> <pool2>/<vol>", "⇧M", "mueve el volumen a otro pool", "moves the volume to another pool"),
        both("storage volume delete <pool> <vol>", "Supr", "borra el volumen", "deletes the volume"),
        Section(Key::DocsSectionServer),
        split(
            Some("lxd init --auto"),
            Some("admin init --auto"),
            "0 Enter",
            "inicializa el daemon con valores por defecto",
            "initializes the daemon with defaults",
        ),
        both("query /1.0", "", "consulta cruda a la API REST", "raw REST API query"),
        both("operation list", "⇧O", "operaciones en curso", "running operations"),
        both("warning list", "⇧W", "advertencias del daemon", "daemon warnings"),
        both("monitor [--pretty]", "", "stream de eventos en vivo", "live event stream"),
        split(None, Some("top"), "", "uso de recursos por instancia en vivo", "live per-instance resource usage"),
        Section(Key::DocsSectionRemote),
        both("--project <p> <comando>", "F2", "corre el comando en ese proyecto", "runs the command in that project"),
        both("project list", "F2", "proyectos (aislamiento multi-tenant)", "projects (multi-tenant isolation)"),
        both("project create <p> [-c clave=valor]", "F2 N", "crea un proyecto", "creates a project"),
        both("project show <p> / project info <p>", "F2 I", "config y uso de límites", "config and limit usage"),
        both("project set <p> <clave>=<valor>", "F2 O", "cambia la config del proyecto", "changes the project config"),
        both("project delete <p>", "F2 Supr", "borra un proyecto vacío", "deletes an empty project"),
        both("copy <inst> <nombre> --target-project <p>", "D", "clona la instancia en otro proyecto", "clones the instance into another project"),
        both("move <inst> <nombre> --target-project <p>", "M", "mueve la instancia (detenida) a otro proyecto", "moves the (stopped) instance to another project"),
        both("project switch <p>", "", "cambia el proyecto del cliente, también fuera de la TUI", "switches the client's project, outside the TUI too"),
        both("remote list / remote add <nombre> <url|token>", "", "otros servidores y catálogos", "other servers and catalogs"),
        both("cluster list", "", "miembros del cluster", "cluster members"),
    ]
}

/// Líneas lógicas del modal (cota del scroll en `App::on_docs_key`; mismo
/// criterio que `help::line_count`, sin contar el wrapping). Cada comando
/// ocupa dos líneas, cada sección una más el blanco que la precede.
pub fn line_count() -> u16 {
    (entries().len() * 2 + 1) as u16
}

/// Referencia de comandos de LXD/Incus: modal de sólo lectura. ←→ alterna la
/// sintaxis entre backends (arranca en el detectado), ↑↓/PgUp/PgDn/Home/End
/// desplazan, cualquier otra tecla cierra.
pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let theme = &app.theme;
    let lang = app.lang;
    let cli = app.docs_backend;

    let modal = panel::centered(area, 86, 90);
    frame.render_widget(Clear, modal);

    let title = format!("{} · {}", i18n::t(lang, Key::DocsTitle), backend_name(cli));
    let block = panel::block(theme, &title, theme.accent_primary, true);
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let mut lines = vec![Line::from(Span::styled(i18n::t(lang, Key::DocsHint), theme.label_style()))];
    for entry in entries() {
        match entry {
            Entry::Section(key) => {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(i18n::t(lang, key), theme.style_for_bold())));
            }
            Entry::Cmd(cmd) => lines.extend(cmd_lines(theme, lang, cli, &cmd)),
        }
    }

    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }).scroll((app.docs_scroll, 0)),
        inner,
    );
}

fn backend_name(cli: Cli) -> &'static str {
    match cli {
        Cli::Incus => "Incus",
        Cli::Lxc => "LXD",
    }
}

/// El binario delante del comando, salvo que la fila ya traiga el suyo: la
/// inicialización de LXD la hace el binario `lxd`, no el cliente `lxc`.
fn full_command(cli: Cli, syntax: &str) -> String {
    if syntax.starts_with("lxd ") { format!("  {syntax}") } else { format!("  {} {syntax}", cli.binary()) }
}

fn cmd_lines(theme: &Theme, lang: Lang, cli: Cli, cmd: &Cmd) -> [Line<'static>; 2] {
    let syntax = match cli {
        Cli::Incus => cmd.incus,
        Cli::Lxc => cmd.lxc,
    };
    let key = if cmd.key.is_empty() { String::new() } else { format!("  [{}]", cmd.key) };
    let first = match syntax {
        Some(syntax) => Line::from(vec![
            Span::styled(full_command(cli, syntax), theme.style_for_color(theme.accent_secondary)),
            Span::styled(key, theme.style_for_color(theme.accent_primary)),
        ]),
        None => Line::from(Span::styled(
            format!("  {}", i18n::t(lang, Key::DocsNotAvailableTemplate).replacen("{}", backend_name(cli), 1)),
            theme.label_style(),
        )),
    };
    let description = match lang {
        Lang::Es => cmd.es,
        Lang::En => cmd.en,
    };
    [first, Line::from(Span::styled(format!("      {description}"), theme.label_style()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los comandos que la TUI corre con sintaxis distinta por backend tienen
    /// que figurar distinto acá también (si no, la referencia miente).
    #[test]
    fn los_snapshots_difieren_entre_backends() {
        let snapshot = entries()
            .into_iter()
            .find_map(|e| match e {
                Entry::Cmd(c) if c.key == "⇧S" && c.lxc.is_some_and(|l| l.starts_with("snapshot ")) => Some(c),
                _ => None,
            })
            .expect("fila de snapshot");
        assert_ne!(snapshot.lxc, snapshot.incus);
        assert!(snapshot.incus.unwrap().starts_with("snapshot create"));
    }
}
