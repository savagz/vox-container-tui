pub mod config_form;
pub mod format;
pub mod setup;
pub mod tabs;
pub mod widgets;

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};

use crate::app::App;
use crate::theme::{Status, glyph};
use tabs::Tab;

const SIDEBAR_WIDTH: u16 = 24;
const HEADER_HEIGHT: u16 = 3;
/// Fila libre entre el tablero y la barra de atajos, para que sus marcos no
/// queden pegados. Sólo con alto suficiente: en terminales chicas cada fila
/// del tablero vale más que el aire.
const HELP_BAR_GAP_MIN_HEIGHT: u16 = 24;

pub fn draw(frame: &mut Frame, app: &App) {
    // Fondo de chapa uniforme: sin esto los huecos entre paneles muestran el color
    // por defecto de la terminal y se rompe la ilusión de frente metálico.
    frame.render_widget(Block::default().style(app.theme.base_style()), frame.area());

    let banner_height = if app.lxc_error.is_some() { banner_lines(frame.area().width, app) } else { 0 };
    let help_bar_height = widgets::help_bar::height_for(app, frame.area().width);
    let gap = u16::from(frame.area().height >= HELP_BAR_GAP_MIN_HEIGHT);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(HEADER_HEIGHT),
            Constraint::Length(banner_height),
            Constraint::Min(0),
            Constraint::Length(gap),
            Constraint::Length(help_bar_height),
        ])
        .split(frame.area());

    widgets::header::render(frame, rows[0], app);
    if banner_height > 0 {
        draw_daemon_banner(frame, rows[1], app);
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(SIDEBAR_WIDTH), Constraint::Min(0)])
        .split(rows[2]);

    widgets::sidebar::render(frame, cols[0], app);
    draw_body(frame, cols[1], app);
    widgets::help_bar::render(frame, rows[4], app);

    if let Some(form) = &app.config_form {
        config_form::render(frame, frame.area(), form, &app.theme);
    }
    // Antes que formularios y confirmaciones: se abren desde el selector y van encima.
    if let Some(picker) = &app.project_picker {
        widgets::project_picker::render(frame, frame.area(), picker, app.active_project(), &app.theme, app.lang);
    }
    if let Some(form) = &app.form {
        widgets::form::render(frame, frame.area(), form, &app.theme, app.lang);
    }
    if let Some(confirm) = &app.confirm {
        let project = app.confirm_project(&confirm.action);
        widgets::confirm::render(frame, frame.area(), confirm, project, &app.theme, app.lang);
    }
    if let Some(state) = &app.image_catalog {
        widgets::image_catalog::render(frame, frame.area(), state, &app.theme, app.lang);
    }
    if app.help_open {
        widgets::help::render(frame, frame.area(), app);
    }
    if app.docs_open {
        widgets::docs::render(frame, frame.area(), app);
    }
    if app.info_open {
        widgets::info::render(frame, frame.area(), app);
    }
}

/// Cuántas filas necesita el banner del daemon para no cortar el mensaje: a
/// diferencia del piloto del header (28 caracteres fijos, ilegible con un error
/// real), acá el texto entero entra envuelto en hasta 4 líneas.
fn banner_lines(width: u16, app: &App) -> u16 {
    let Some(err) = &app.lxc_error else { return 0 };
    let prefix_len = 12;
    let usable = width.saturating_sub(2).max(20) as usize;
    let total = prefix_len + err.chars().count();
    let lines = total.saturating_add(usable - 1) / usable;
    (lines.max(1) as u16).min(4)
}

fn draw_daemon_banner(frame: &mut Frame, area: Rect, app: &App) {
    let Some(err) = &app.lxc_error else { return };
    let theme = &app.theme;
    let line = Line::from(vec![
        Span::styled(format!(" {} DAEMON  ", glyph::BOLT), theme.plate_style(theme.error)),
        Span::styled(format!(" {err}"), theme.style_for(Status::Error)),
    ]);
    frame.render_widget(
        Paragraph::new(line).wrap(Wrap { trim: true }).style(theme.base_style()),
        area,
    );
}

fn draw_body(frame: &mut Frame, area: Rect, app: &App) {
    match app.active_tab {
        Tab::Overview => tabs::overview::render(frame, area, app),
        Tab::Containers => tabs::containers::render(frame, area, app),
        Tab::Resources => tabs::resources::render(frame, area, app),
        Tab::Network => tabs::network::render(frame, area, app),
        Tab::Snapshots => tabs::snapshots::render(frame, area, app),
        Tab::Images => tabs::images::render(frame, area, app),
        Tab::Profiles => tabs::profiles::render(frame, area, app),
        Tab::Logs => tabs::logs::render(frame, area, app),
        Tab::Storage => tabs::storage::render(frame, area, app),
        Tab::SystemCheck => tabs::syscheck::render(frame, area, app),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Reload;
    use crate::config::Config;
    use crate::lxc::Backend;
    use crate::setup::SystemCheckState;
    use ratatui::{Terminal, backend::TestBackend};
    use tokio::sync::watch;

    fn app() -> App {
        let config = Config::default();
        let (config_tx, _config_rx) = watch::channel(config.clone());
        let (project_tx, _project_rx) = watch::channel(None);
        // Fuerza modo fixtures en los tests, sin importar el host donde corran.
        unsafe {
            std::env::set_var("VOXCONTAINER_FIXTURES", "1");
        }
        let backend = Backend::detect();
        App::new(
            config,
            Reload { config: config_tx, project: project_tx },
            backend,
            SystemCheckState::new(crate::i18n::Lang::default()),
        )
    }

    /// El tablero se dibuja en terminales chicas sin panics de layout: los
    /// paneles industriales usan restas de ancho que hay que mantener saturadas.
    #[test]
    fn dibuja_el_tablero_en_varios_tamanos() {
        let app = app();
        for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }
    }

    #[test]
    fn dibuja_todas_las_pestanas() {
        let mut app = app();
        for tab in Tab::ALL {
            app.active_tab = tab;
            let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }
    }

    #[test]
    fn dibuja_el_wizard_de_primer_arranque() {
        let state = SystemCheckState::new(crate::i18n::Lang::default());
        let theme = crate::theme::Theme::default();
        for (w, h) in [(120, 40), (80, 24), (60, 20)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal
                .draw(|frame| setup::render_gate(frame, frame.area(), &state, &theme))
                .unwrap();
        }
    }

    #[test]
    fn dibuja_el_overlay_de_configuracion_sobre_el_tablero() {
        let mut app = app();
        app.config_form = Some(crate::config::ConfigForm::new(&app.config));
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|frame| draw(frame, &app)).unwrap();
    }

    /// Modal de descarga de imágenes (catálogo remoto): con catálogo cargado,
    /// con error y cargando — ninguno debe hacer panic de layout en pantallas
    /// chicas.
    #[test]
    fn dibuja_el_modal_de_descarga_de_imagenes() {
        let mut app = app();
        app.active_tab = Tab::Images;

        let states = [
            crate::app::ImageCatalogState {
                catalog: crate::lxc::fixtures::remote_images(),
                ..Default::default()
            },
            crate::app::ImageCatalogState { loading: true, ..Default::default() },
            crate::app::ImageCatalogState {
                error: Some("el daemon no responde".to_string()),
                ..Default::default()
            },
        ];

        for state in states {
            app.image_catalog = Some(state);
            for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal.draw(|frame| draw(frame, &app)).unwrap();
            }
        }
    }

    /// El modal de ayuda (item 2 del pedido: `H` no hacía nada) no debe hacer
    /// panic de layout ni en pantallas angostas.
    #[test]
    fn dibuja_el_modal_de_ayuda() {
        let mut app = app();
        app.help_open = true;
        for tab in Tab::ALL {
            app.active_tab = tab;
            for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal.draw(|frame| draw(frame, &app)).unwrap();
            }
        }
    }

    /// Pestaña PROFILES: popup de `lxc profile show` (tecla `i`), form de
    /// límites de perfil (tecla `l`, `lxc profile set`) y form de perfil nuevo
    /// con el campo de descripción agregado — ninguno debe hacer panic de
    /// layout en pantallas chicas.
    #[test]
    fn dibuja_los_popups_nuevos_de_profiles() {
        let mut app = app();
        app.active_tab = Tab::Profiles;
        app.info_open = true;
        app.info_target = Some("default".to_string());
        app.info_text = Some(crate::lxc::fixtures::profile_show("default"));

        for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }
        app.info_open = false;

        for kind in [crate::app::FormKind::ProfileLimits, crate::app::FormKind::NewProfile] {
            app.form = Some(crate::app::ActionForm {
                kind,
                target: "default".to_string(),
                labels: vec!["a", "b"],
                values: vec![String::new(), String::new()],
                select_options: vec![None, None],
                focus: 0,
                error: None,
            });
            for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal.draw(|frame| draw(frame, &app)).unwrap();
            }
        }
    }

    /// Pestaña STORAGE: tabla de pools, drill-down a volúmenes de un pool
    /// (`storage_drill`) y el form de pool nuevo con el selector cíclico de
    /// driver (`◀ ▶`, item 2 del pedido) — ninguno debe hacer panic de layout.
    #[test]
    fn dibuja_las_vistas_de_storage() {
        let mut app = app();
        app.active_tab = Tab::Storage;

        for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }

        app.storage_drill = Some("default".to_string());
        for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }
        app.storage_drill = None;

        app.form = Some(crate::app::ActionForm {
            kind: crate::app::FormKind::NewPool,
            target: String::new(),
            labels: vec!["a", "b", "c"],
            values: vec!["pool1".to_string(), "dir".to_string(), String::new()],
            select_options: vec![
                None,
                Some(crate::lxc::STORAGE_DRIVERS.iter().map(|d| d.to_string()).collect()),
                None,
            ],
            focus: 1,
            error: None,
        });
        for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }
    }

    /// Popup de `lxc info` + `lxc config show` (pestaña CONTAINERS, tecla `i`):
    /// cargando, con texto corto, sin instancia objetivo, y con texto largo
    /// desplazado hasta el fondo (`info_scroll` en el límite) — ninguno debe
    /// hacer panic de layout ni de índice fuera de rango.
    #[test]
    fn dibuja_el_popup_de_info() {
        let mut app = app();
        app.active_tab = Tab::Containers;
        app.info_open = true;

        let combined = {
            let info = crate::lxc::fixtures::instance_info("voxpbx-01");
            let config = crate::lxc::fixtures::instance_config_show("voxpbx-01");
            format!("== lxc info ==\n{info}\n== lxc config show ==\n{config}")
        };
        let long_text = (0..200).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");

        for (loading, target, text, scroll) in [
            (true, Some("voxpbx-01".to_string()), None, 0),
            (false, Some("voxpbx-01".to_string()), Some(combined), 0),
            (false, None, None, 0),
            // Scroll más allá del contenido: el widget lo tiene que acotar solo.
            (false, Some("voxpbx-01".to_string()), Some(long_text.clone()), u16::MAX),
        ] {
            app.info_loading = loading;
            app.info_target = target;
            app.info_text = text;
            app.info_scroll = scroll;
            for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal.draw(|frame| draw(frame, &app)).unwrap();
            }
        }
    }

    /// La barra de atajos inferior (item 3: se recortaba en terminales chicas)
    /// tiene que crecer en altura en vez de cortar texto — probamos que no
    /// panickee en varios anchos con la pestaña CONTAINERS (la de más atajos).
    #[test]
    fn la_barra_de_atajos_crece_en_terminales_angostas() {
        let mut app = app();
        app.active_tab = Tab::Containers;
        for (w, h) in [(120, 40), (60, 20), (30, 15), (15, 10)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &app)).unwrap();
        }
    }

    /// El banner de error del daemon (items 1/3: antes se cortaba a 28
    /// caracteres en el header) no debe hacer panic de layout ni en pantallas
    /// angostas, sea cual sea el largo del mensaje.
    #[test]
    fn dibuja_el_banner_de_error_del_daemon_en_es_y_en() {
        let mut app = app();
        app.lxc_error = Some(
            "no se pudo interpretar la respuesta de `incus list --format json`: \
             invalid type: null, expected a sequence at line 1 column 4821"
                .to_string(),
        );
        for lang in [crate::i18n::Lang::Es, crate::i18n::Lang::En] {
            app.lang = lang;
            for (w, h) in [(120, 40), (40, 12), (20, 6)] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal.draw(|frame| draw(frame, &app)).unwrap();
            }
        }
    }

    // -- flujos de las acciones agregadas desde las guías LXD/LXC --

    use crate::app::{FormKind, PendingAction};
    use crate::event::AppEvent;
    use crate::lxc::{Inventory, fixtures};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    /// App con las instancias y el inventario falsos ya cargados, como los
    /// dejaría el poller.
    fn loaded_app() -> App {
        let mut app = app();
        app.on_event(AppEvent::InstancesUpdated(fixtures::instances()));
        app.on_event(AppEvent::InventoryUpdated(Inventory {
            server: Some(fixtures::server_info()),
            networks: fixtures::networks(),
            images: fixtures::images(),
            pools: fixtures::pools(),
            volumes: fixtures::volumes(),
            profiles: fixtures::profiles(),
            projects: fixtures::projects(),
            current_project: Some("default".to_string()),
        }));
        app
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_event(AppEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn draw_all_sizes(app: &App) {
        for (w, h) in [(120, 40), (80, 24), (40, 12), (20, 6)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, app)).unwrap();
        }
    }

    #[test]
    fn nueva_instancia_arma_las_opciones_de_launch() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('n'));
        let form = app.form.as_mut().expect("abre el form");
        assert_eq!(form.kind, FormKind::NewInstance);
        assert_eq!(form.labels.len(), 8);
        form.values = ["ubuntu:24.04", "vm01", "n", "vm", "default, web", "2", "4GiB", "30GiB"]
            .iter()
            .map(|v| v.to_string())
            .collect();
        draw_all_sizes(&app);
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::Launch { image, name, start, opts }) => {
                assert_eq!((image.as_str(), name.as_str(), start), ("ubuntu:24.04", "vm01", false));
                assert!(opts.vm);
                assert_eq!(opts.profiles, vec!["default".to_string(), "web".to_string()]);
                assert_eq!(
                    opts.config,
                    vec![
                        ("limits.cpu".to_string(), "2".to_string()),
                        ("limits.memory".to_string(), "4GiB".to_string()),
                    ]
                );
                assert_eq!(opts.root_size.as_deref(), Some("30GiB"));
            }
            other => panic!("se esperaba Launch, vino {other:?}"),
        }
    }

    #[test]
    fn nueva_instancia_sin_opciones_conserva_el_comportamiento_historico() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('n'));
        let form = app.form.as_mut().unwrap();
        form.values[0] = "ubuntu:24.04".to_string();
        form.values[1] = "web01".to_string();
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::Launch { start, opts, .. }) => {
                assert!(start);
                assert_eq!(opts, crate::lxc::LaunchOptions::default());
            }
            other => panic!("se esperaba Launch, vino {other:?}"),
        }
    }

    #[test]
    fn quitar_config_pide_al_menos_una_clave() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('U'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::UnsetConfigKeys);
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some(), "sin claves no despacha");
        assert!(app.take_pending().is_none());

        type_text(&mut app, "limits.memory, limits.cpu");
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::UnsetConfigKeys { keys, .. }) => {
                assert_eq!(keys, vec!["limits.memory".to_string(), "limits.cpu".to_string()]);
            }
            other => panic!("se esperaba UnsetConfigKeys, vino {other:?}"),
        }
    }

    #[test]
    fn transferir_archivos_valida_rutas_y_direccion() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('f'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::TransferFile);
        draw_all_sizes(&app);
        // Ruta local vacía: no despacha.
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some());

        let form = app.form.as_mut().unwrap();
        form.values = ["pull", "/tmp/destino", "/etc/hostname", "s"].iter().map(|v| v.to_string()).collect();
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::TransferFile { push, local, remote, recursive, .. }) => {
                assert!(!push && recursive);
                assert_eq!((local.as_str(), remote.as_str()), ("/tmp/destino", "/etc/hostname"));
            }
            other => panic!("se esperaba TransferFile, vino {other:?}"),
        }
    }

    #[test]
    fn devices_proxy_con_atajo_de_puertos_y_remove() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('t'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::Device);
        draw_all_sizes(&app);

        app.form.as_mut().unwrap().values[2] = "8080:80".to_string();
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::AddDevice { device, kind, pairs, .. }) => {
                assert_eq!((device.as_str(), kind.as_str()), ("proxy-8080", "proxy"));
                assert_eq!(pairs[0], ("listen".to_string(), "tcp:0.0.0.0:8080".to_string()));
                assert_eq!(pairs[1], ("connect".to_string(), "tcp:127.0.0.1:80".to_string()));
            }
            other => panic!("se esperaba AddDevice, vino {other:?}"),
        }

        // disk sin `path`: parámetros inválidos.
        press(&mut app, KeyCode::Char('t'));
        let form = app.form.as_mut().unwrap();
        form.values = ["disk", "datos", "source=/srv"].iter().map(|v| v.to_string()).collect();
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some());

        let form = app.form.as_mut().unwrap();
        form.values = ["remove", "datos", ""].iter().map(|v| v.to_string()).collect();
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::RemoveDevice { .. })));
    }

    #[test]
    fn publicar_instancia_acepta_alias_opcional() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('B'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::PublishInstance);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::PublishInstance { alias: None, .. })));
    }

    #[test]
    fn network_borrar_exige_el_nombre_y_el_popup_refresca_su_propio_comando() {
        let mut app = loaded_app();
        app.active_tab = Tab::Network;
        let net = app.inventory.networks[0].name.clone();

        press(&mut app, KeyCode::Delete);
        assert!(app.confirm.is_some());
        press(&mut app, KeyCode::Enter);
        assert!(app.take_pending().is_none(), "sin tipear el nombre no borra");
        type_text(&mut app, &net);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::DeleteNetwork(n)) if n == net));

        press(&mut app, KeyCode::Char('i'));
        assert!(app.info_open);
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchNetworkInfo(n)) if n == net));
        // `R` dentro del popup re-pide el comando de la red, no el de una instancia.
        press(&mut app, KeyCode::Char('R'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchNetworkInfo(n)) if n == net));

        app.info_open = false;
        press(&mut app, KeyCode::Char('o'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::NetworkConfigKeys);
        type_text(&mut app, "ipv4.nat=true");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::SetNetworkKeys { .. })));
    }

    #[test]
    fn images_info_export_e_import() {
        let mut app = loaded_app();
        app.active_tab = Tab::Images;

        press(&mut app, KeyCode::Char('i'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchImageInfo(_))));
        app.info_open = false;

        press(&mut app, KeyCode::Char('E'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::ExportImage);
        draw_all_sizes(&app);
        press(&mut app, KeyCode::Esc);

        press(&mut app, KeyCode::Char('I'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::ImportImage);
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some(), "sin archivo no despacha");
        type_text(&mut app, "/tmp/img.tar.xz");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "mi-imagen");
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::ImportImage { path, alias }) => {
                assert_eq!(path, "/tmp/img.tar.xz");
                assert_eq!(alias.as_deref(), Some("mi-imagen"));
            }
            other => panic!("se esperaba ImportImage, vino {other:?}"),
        }
    }

    #[test]
    fn storage_volumen_info_snapshot_y_mover() {
        let mut app = loaded_app();
        app.active_tab = Tab::Storage;
        press(&mut app, KeyCode::Enter);
        assert!(app.storage_drill.is_some());

        press(&mut app, KeyCode::Char('i'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchVolumeInfo { .. })));
        app.info_open = false;

        press(&mut app, KeyCode::Char('S'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::SnapshotVolume);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::SnapshotVolume { snap: Some(_), .. })));

        // Con un solo pool no hay destino posible: el form lo rechaza.
        press(&mut app, KeyCode::Char('M'));
        assert_eq!(app.form.as_ref().unwrap().kind, FormKind::MoveVolume);
        draw_all_sizes(&app);
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some());
        assert!(app.take_pending().is_none());
    }

    #[test]
    fn logs_operaciones_y_advertencias() {
        let mut app = loaded_app();
        app.active_tab = Tab::Logs;
        press(&mut app, KeyCode::Char('O'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchOperations)));
        draw_all_sizes(&app);
        press(&mut app, KeyCode::Char('R'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchOperations)));
        app.info_open = false;
        press(&mut app, KeyCode::Char('W'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchWarnings)));
    }

    #[test]
    fn la_ayuda_y_la_barra_incluyen_las_teclas_nuevas() {
        let mut app = loaded_app();
        for tab in [Tab::Containers, Tab::Network, Tab::Images, Tab::Logs, Tab::Storage] {
            app.active_tab = tab;
            draw_all_sizes(&app);
        }
        app.help_open = true;
        draw_all_sizes(&app);
    }

    fn instance_named(name: &str) -> crate::lxc::Instance {
        let mut inst = fixtures::instances().remove(0);
        inst.name = name.to_string();
        inst
    }

    #[test]
    fn el_filtro_mueve_la_seleccion_a_la_fila_resaltada() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected_instance_name.as_deref(), Some("db-cache"));

        press(&mut app, KeyCode::Char('/'));
        type_text(&mut app, "web");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.containers_row, 0);
        assert_eq!(app.selected_instance_name.as_deref(), Some("web-edge"));

        press(&mut app, KeyCode::Char('x'));
        assert!(matches!(app.take_pending(), Some(PendingAction::Stop(name)) if name == "web-edge"));
    }

    #[test]
    fn una_instancia_nueva_no_corre_la_seleccion() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected_instance_name.as_deref(), Some("build-runner"));

        let mut instances = fixtures::instances();
        instances.insert(0, instance_named("aaa-nueva"));
        app.on_event(AppEvent::InstancesUpdated(instances));
        assert_eq!(app.containers_row, 2);
        assert_eq!(app.selected_instance_name.as_deref(), Some("build-runner"));
    }

    #[test]
    fn borrar_la_seleccionada_adopta_la_fila_que_queda_resaltada() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::End);
        assert_eq!(app.selected_instance_name.as_deref(), Some("web-edge"));

        let instances: Vec<_> = fixtures::instances().into_iter().filter(|i| i.name != "web-edge").collect();
        app.on_event(AppEvent::InstancesUpdated(instances));
        assert_eq!(app.containers_row, 2);
        assert_eq!(app.selected_instance_name.as_deref(), Some("db-cache"));
    }

    #[test]
    fn los_volumenes_de_instancia_no_se_tratan_como_custom() {
        let mut app = loaded_app();
        app.inventory.volumes.insert(0, crate::lxc::VolumeEntry {
            pool: "default".into(),
            name: "shared-data".into(),
            kind: "container".into(),
            content_type: "filesystem".into(),
            used_by: vec![],
        });
        app.active_tab = Tab::Storage;
        press(&mut app, KeyCode::Enter);

        for key in [KeyCode::Delete, KeyCode::Char('b'), KeyCode::Char('u'), KeyCode::Char('m')] {
            press(&mut app, key);
            assert!(app.confirm.is_none() && app.form.is_none(), "{key:?} no debe abrir nada");
            assert!(app.toast.is_some());
        }

        press(&mut app, KeyCode::Char('o'));
        type_text(&mut app, "size=20GiB");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(
            app.take_pending(),
            Some(PendingAction::SetVolumeConfigKeys { pool, name, .. }) if pool == "default" && name == "container/shared-data"
        ));
    }

    #[test]
    fn forzar_detencion_exige_el_nombre() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('X'));
        assert!(app.confirm.is_some());
        draw_all_sizes(&app);
        type_text(&mut app, "voxpbx-01");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::ForceStop(name)) if name == "voxpbx-01"));
    }

    #[test]
    fn desconectar_red_propone_la_seleccionada_y_pide_confirmacion() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Down);
        assert_eq!(app.selected_instance_name.as_deref(), Some("db-cache"));

        app.active_tab = Tab::Network;
        press(&mut app, KeyCode::Char('u'));
        let form = app.form.as_ref().unwrap();
        assert_eq!(form.kind, FormKind::DetachNetwork);
        assert_eq!(form.values[0], "db-cache");
        draw_all_sizes(&app);

        press(&mut app, KeyCode::Enter);
        assert!(app.take_pending().is_none());
        assert!(app.confirm.is_some());
        draw_all_sizes(&app);
        type_text(&mut app, "db-cache");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(
            app.take_pending(),
            Some(PendingAction::DetachNetwork { network, instance, device: None })
                if network == "incusbr0" && instance == "db-cache"
        ));
    }

    #[test]
    fn desconectar_red_sin_seleccionada_que_la_use_cae_a_la_primera() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::End);
        app.active_tab = Tab::Network;
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.form.as_ref().unwrap().values[0], "voxpbx-01");
    }

    fn screen(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        buffer.content.chunks(width as usize).map(|row| row.iter().map(|c| c.symbol()).collect::<String>() + "\n").collect()
    }

    fn scoped(project: Option<&str>, event: AppEvent) -> AppEvent {
        AppEvent::Scoped { project: project.map(str::to_string), event: Box::new(event) }
    }

    /// Elige `lab` en el selector y entrega sus instancias.
    fn lab_app() -> App {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);
        app.on_event(scoped(Some("lab"), AppEvent::InstancesUpdated(fixtures::instances_in(Some("lab")))));
        app
    }

    #[test]
    fn cambiar_de_proyecto_limpia_la_vista_y_avisa_al_poller() {
        let mut app = loaded_app();
        let project_rx = app.reload.project.subscribe();
        app.active_tab = Tab::Containers;
        app.filter_input = "vox".into();
        press(&mut app, KeyCode::F(2));
        draw_all_sizes(&app);
        // El cursor arranca en el proyecto actual del cliente.
        assert_eq!(app.project_picker.as_ref().unwrap().row, 0);
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Enter);

        assert!(app.project_picker.is_none());
        assert_eq!(app.project.as_deref(), Some("lab"));
        assert_eq!(project_rx.borrow().as_deref(), Some("lab"));
        assert!(app.instances.is_empty() && app.filter_input.is_empty());
        assert!(app.selected_instance_name.is_none() && app.inventory.networks.is_empty());
        // Sin instancias cargadas, una tecla de ciclo de vida no actúa.
        press(&mut app, KeyCode::Char('x'));
        assert!(app.take_pending().is_none());
    }

    #[test]
    fn una_respuesta_tardia_del_proyecto_anterior_se_descarta() {
        let mut app = lab_app();
        app.on_event(scoped(None, AppEvent::InstancesUpdated(fixtures::instances())));
        app.on_event(scoped(None, AppEvent::LxcError("viejo".into())));
        assert_eq!(app.instances.len(), 1);
        assert_eq!(app.selected_instance_name.as_deref(), Some("lab-web"));
        assert!(app.lxc_error.is_none());
    }

    #[test]
    fn esc_cierra_el_selector_sin_cambiar_de_proyecto() {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Esc);
        assert!(app.project_picker.is_none() && app.project.is_none());
        assert_eq!(app.instances.len(), fixtures::instances().len());
    }

    #[test]
    fn el_proyecto_se_ve_en_la_cabecera_y_en_la_confirmacion() {
        let mut app = lab_app();
        for (lang, text) in [(crate::i18n::Lang::Es, "PROYECTO lab"), (crate::i18n::Lang::En, "PROJECT lab")] {
            app.lang = lang;
            assert!(screen(&app, 80, 24).contains(text), "{}", screen(&app, 80, 24));
        }
        app.lang = crate::i18n::Lang::Es;
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Delete);
        assert!(screen(&app, 120, 40).contains("proyecto: lab"));
    }

    /// `lab` no tiene redes propias: borrar una desde ahí borra la de `default`.
    #[test]
    fn lo_heredado_se_avisa_y_se_confirma_como_de_default() {
        let mut app = lab_app();
        app.inventory.networks = fixtures::networks();
        app.active_tab = Tab::Network;
        assert!(screen(&app, 120, 40).contains("heredado de default"));
        press(&mut app, KeyCode::Delete);
        assert!(screen(&app, 120, 40).contains("proyecto: default"));
        press(&mut app, KeyCode::Esc);
        app.active_tab = Tab::Profiles;
        assert!(!screen(&app, 120, 40).contains("heredado de default"));
    }

    #[test]
    fn desconectar_red_ofrece_solo_instancias_del_proyecto_activo() {
        let mut app = loaded_app();
        app.active_tab = Tab::Network;
        press(&mut app, KeyCode::Char('u'));
        let options = app.form.as_ref().unwrap().select_options[0].clone().unwrap();
        assert_eq!(options, ["voxpbx-01", "db-cache"]);

        let mut app = lab_app();
        app.inventory.networks = fixtures::networks();
        app.active_tab = Tab::Network;
        press(&mut app, KeyCode::Char('u'));
        assert_eq!(app.form.as_ref().unwrap().select_options[0].clone().unwrap(), ["lab-web"]);
    }

    #[test]
    fn el_atajo_de_proyecto_no_tapa_el_de_salir() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        for lang in [crate::i18n::Lang::Es, crate::i18n::Lang::En] {
            app.lang = lang;
            for width in 150..=220 {
                let text = screen(&app, width, 44);
                assert!(text.contains(" F2") && text.contains("Q\u{a0}"), "{width}\n{text}");
            }
        }
    }

    #[test]
    fn con_un_solo_proyecto_la_interfaz_no_cambia() {
        let mut app = loaded_app();
        app.inventory.projects.truncate(1);
        let text = screen(&app, 160, 40);
        assert!(!text.contains("PROYECTO") && !text.contains("F2"), "{text}");
        app.inventory.projects.clear();
        press(&mut app, KeyCode::F(2));
        assert!(app.project_picker.is_none() && app.toast.is_some());
    }

    #[test]
    fn crear_proyecto_manda_features_y_devices_del_perfil() {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Char('n'));
        draw_all_sizes(&app);
        // El formulario se dibuja encima del selector, que sigue abierto.
        let text = screen(&app, 80, 24);
        assert!(text.contains("LXC PROJECT CREATE") && text.contains("RED (perfil default)"), "{text}");
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some());
        type_text(&mut app, "qa");
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::CreateProject { name, description, config, pool, network }) => {
                assert_eq!((name.as_str(), description), ("qa", None));
                let config: Vec<_> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                assert_eq!(
                    config,
                    [("features.images", "true"), ("features.profiles", "true"), ("features.networks", "false")]
                );
                assert_eq!(pool.as_deref(), Some(fixtures::pools()[0].name.as_str()));
                assert_eq!(network.as_deref(), Some("incusbr0"));
            }
            other => panic!("{other:?}"),
        }
        assert!(app.project_picker.is_some());
    }

    /// Sin perfiles propios, agregarle devices al perfil `default` modificaría
    /// el del proyecto `default`.
    #[test]
    fn crear_proyecto_sin_perfiles_propios_no_toca_el_perfil_compartido() {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Char('n'));
        type_text(&mut app, "qa");
        for _ in 0..3 {
            press(&mut app, KeyCode::Tab);
        }
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Enter);
        let Some(PendingAction::CreateProject { config, pool, network, .. }) = app.take_pending() else { panic!() };
        assert!(config.contains(&("features.profiles".to_string(), "false".to_string())));
        assert!(pool.is_none() && network.is_none());
    }

    #[test]
    fn borrar_proyecto_exige_el_nombre_y_protege_los_que_estan_en_uso() {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Delete);
        assert!(app.confirm.is_none() && app.toast.is_some());

        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Delete);
        // El proyecto es del servidor: no se muestra "proyecto: ..." aparte.
        assert!(!screen(&app, 120, 40).contains("proyecto: "));
        type_text(&mut app, "la");
        press(&mut app, KeyCode::Enter);
        assert!(app.take_pending().is_none());
        type_text(&mut app, "b");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::DeleteProject(name)) if name == "lab"));

        // El elegido en la TUI y el actual del cliente tampoco se borran.
        let mut app = lab_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Delete);
        assert!(app.confirm.is_none());
        let mut app = loaded_app();
        app.project = Some("default".into());
        app.inventory.current_project = Some("lab".into());
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Delete);
        assert!(app.confirm.is_none());
    }

    #[test]
    fn info_y_config_de_proyecto_salen_del_selector() {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Down);
        press(&mut app, KeyCode::Char('i'));
        assert!(matches!(app.take_pending(), Some(PendingAction::FetchProjectInfo(name)) if name == "lab"));
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('o'));
        type_text(&mut app, "limits.instances=5,restricted=false");
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::SetProjectKeys { name, pairs }) => assert_eq!((name.as_str(), pairs.len()), ("lab", 2)),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn el_selector_se_actualiza_sin_mover_el_cursor_de_proyecto() {
        let mut app = loaded_app();
        press(&mut app, KeyCode::F(2));
        press(&mut app, KeyCode::Down);
        let mut inventory = app.inventory.clone();
        let mut nuevo = inventory.projects[1].clone();
        nuevo.name = "kilo".into();
        inventory.projects.insert(1, nuevo);
        app.on_event(AppEvent::InventoryUpdated(inventory.clone()));
        let picker = app.project_picker.as_ref().unwrap();
        assert_eq!((picker.projects.len(), picker.row), (3, 2));
        // Borrado el que estaba bajo el cursor, queda uno válido.
        inventory.projects.truncate(1);
        app.on_event(AppEvent::InventoryUpdated(inventory));
        assert_eq!(app.project_picker.as_ref().unwrap().row, 0);
        for lang in [crate::i18n::Lang::Es, crate::i18n::Lang::En] {
            app.lang = lang;
            let text = screen(&app, 80, 24);
            assert!(text.contains(crate::i18n::t(lang, crate::i18n::Key::HbConfigKeys)), "{text}");
            assert!(text.contains(crate::i18n::t(lang, crate::i18n::Key::DeleteKeyName)), "{text}");
        }
    }

    #[test]
    fn clonar_en_otro_proyecto_lo_pide_como_destino() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('d'));
        assert!(screen(&app, 80, 24).contains("PROYECTO DESTINO"));
        press(&mut app, KeyCode::Enter);
        // Sin cambiarlo, el comando es el de siempre.
        assert!(matches!(app.take_pending(), Some(PendingAction::Copy { project: None, .. })));

        press(&mut app, KeyCode::Char('d'));
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::Copy { project: Some(p), .. }) if p == "lab"));
    }

    #[test]
    fn mover_a_otro_proyecto_conserva_el_nombre_y_exige_que_este_detenida() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        let name = app.selected_instance().unwrap().name.clone();
        app.instances.iter_mut().find(|i| i.name == name).unwrap().status = crate::lxc::InstanceStatus::Running;
        press(&mut app, KeyCode::Char('m'));
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Enter);
        assert!(app.take_pending().is_none());
        assert!(app.form.as_ref().unwrap().error.is_some());

        app.instances.iter_mut().find(|i| i.name == name).unwrap().status = crate::lxc::InstanceStatus::Stopped;
        press(&mut app, KeyCode::Enter);
        match app.take_pending() {
            Some(PendingAction::MoveToProject { old, new, project }) => {
                assert_eq!((old, new, project.as_str()), (name.clone(), name, "lab"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn con_un_solo_proyecto_clonar_y_renombrar_no_piden_destino() {
        let mut app = loaded_app();
        app.inventory.projects.truncate(1);
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('m'));
        assert_eq!(app.form.as_ref().unwrap().labels.len(), 1);
        type_text(&mut app, "x");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(app.take_pending(), Some(PendingAction::Rename { .. })));
    }

    #[test]
    fn override_de_device_pide_nombre_y_claves() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Right);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.form.as_ref().unwrap().values[0], "override");
        press(&mut app, KeyCode::Enter);
        assert!(app.form.as_ref().unwrap().error.is_some());

        press(&mut app, KeyCode::Down);
        type_text(&mut app, "eth0");
        press(&mut app, KeyCode::Down);
        type_text(&mut app, "ipv4.address=10.10.10.50");
        press(&mut app, KeyCode::Enter);
        assert!(matches!(
            app.take_pending(),
            Some(PendingAction::OverrideDevice { name, device, pairs })
                if name == "voxpbx-01" && device == "eth0" && pairs[0].1 == "10.10.10.50"
        ));
    }

    #[test]
    fn docs_se_abre_con_signo_de_pregunta_y_alterna_backend() {
        use crate::lxc::cli::Cli;
        let mut app = loaded_app();
        press(&mut app, KeyCode::Char('?'));
        assert!(app.docs_open);
        let start = app.docs_backend;
        draw_all_sizes(&app);
        press(&mut app, KeyCode::Right);
        assert_ne!(app.docs_backend, start);
        draw_all_sizes(&app);
        press(&mut app, KeyCode::End);
        assert!(app.docs_scroll > 0);
        press(&mut app, KeyCode::Left);
        assert_eq!(app.docs_backend, start);
        assert!(matches!(app.docs_backend, Cli::Lxc | Cli::Incus));
        press(&mut app, KeyCode::Esc);
        assert!(!app.docs_open);
    }

    #[test]
    fn iniciar_ahora_se_precarga_en_el_idioma_activo() {
        let mut app = loaded_app();
        app.active_tab = Tab::Containers;
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.form.as_ref().unwrap().values[2], "s");
        press(&mut app, KeyCode::Esc);
        app.lang = crate::i18n::Lang::En;
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.form.as_ref().unwrap().values[2], "y");
    }

    #[test]
    fn nueva_instancia_funciona_sin_instancias() {
        let mut app = app();
        app.active_tab = Tab::Containers;
        assert!(app.instances.is_empty());
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(app.form.as_ref().map(|f| f.kind), Some(FormKind::NewInstance));
    }
}
