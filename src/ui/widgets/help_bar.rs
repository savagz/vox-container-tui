use ratatui::{
    Frame,
    layout::Rect,
    style::Color,
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap},
};

use crate::app::App;
use crate::i18n::{self, Key};
use crate::theme::Theme;
use crate::ui::tabs::Tab;

/// Filas y columnas que ocupa el marco (borde + margen interior horizontal):
/// `height_for` y `render` tienen que descontar lo mismo para no cortar atajos.
const FRAME_ROWS: u16 = 2;
const FRAME_COLS: u16 = 4;

/// Marco de la barra: mismo borde que los paneles del tablero, para que no
/// quede pegada al recuadro principal, con un espacio de margen a cada lado.
/// Con un aviso activo el borde toma el color de su estado.
fn frame_block<'a>(theme: &Theme, border: Color) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(theme.style_for_color(border))
        .padding(Padding::horizontal(1))
        .style(theme.base_style())
}

/// Barra inferior: teclas grabadas como capuchones de tecla, contextuales según
/// la sección activa. Si hay un aviso reciente ocupa la barra hasta la próxima
/// tecla — igual que un mensaje de panel de control real.
pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let theme = &app.theme;
    let lang = app.lang;

    if let Some((message, status)) = &app.toast {
        let line = Line::from(vec![
            Span::styled(i18n::t(lang, Key::HbNotice), theme.plate_style(theme.color_for(*status))),
            Span::styled(format!(" {message}"), theme.style_for(*status)),
        ]);
        let block = frame_block(theme, theme.color_for(*status));
        frame.render_widget(Paragraph::new(line).block(block), area);
        return;
    }

    let spans = build_spans(app);
    frame.render_widget(
        Paragraph::new(Line::from(spans)).wrap(Wrap { trim: true }).block(frame_block(theme, theme.border)),
        area,
    );
}

/// Cuántas filas necesita la barra para no cortar atajos. Cada atajo son dos
/// spans (capuchón + acción) que el wrap no separa, así que se acomodan de a
/// uno: dividir el total de caracteres por el ancho ignoraba el hueco que deja
/// cada salto y, por una línea de menos, se perdía `Q`.
pub fn height_for(app: &App, width: u16) -> u16 {
    if app.toast.is_some() {
        return 1 + FRAME_ROWS;
    }
    let spans = build_spans(app);
    let usable = width.saturating_sub(FRAME_COLS).max(1) as usize;
    let mut lines: u16 = 1;
    let mut used = 0;
    for shortcut in spans.chunks(2) {
        let text: String = shortcut.iter().map(|s| s.content.as_ref()).collect();
        // El espacio inicial se recorta al empezar la línea; los finales pueden
        // quedar afuera del ancho.
        let needed = text.trim_end_matches(' ').chars().count();
        if used > 0 && used + needed > usable {
            lines += 1;
            used = 0;
        }
        used += text.chars().count() - usize::from(used == 0);
    }
    // `F2` sólo aparece con proyectos: su línea extra evita que, en la pestaña
    // con más atajos, empuje a `Q` fuera de la barra.
    let max_lines = if app.project_label().is_some() { 4 } else { 3 };
    lines.min(max_lines) + FRAME_ROWS
}

fn build_spans(app: &App) -> Vec<Span<'static>> {
    let theme = &app.theme;
    let lang = app.lang;

    let mut spans = vec![
        key(theme, "TAB", theme.accent_secondary),
        label(theme, i18n::t(lang, Key::HbView)),
        key(theme, "1-9", theme.accent_secondary),
        label(theme, i18n::t(lang, Key::HbJump)),
        key(theme, "↑↓", theme.accent_secondary),
        label(theme, i18n::t(lang, Key::HbNavigate)),
    ];
    if app.project_label().is_some() {
        spans.push(key(theme, "F2", theme.accent_primary));
        spans.push(label(theme, i18n::t(lang, Key::HbProject)));
    }

    spans.extend(match app.active_tab {
        Tab::Containers => vec![
            key(theme, "S", theme.ok),
            label(theme, i18n::t(lang, Key::HbStart)),
            key(theme, "X", theme.warning),
            label(theme, i18n::t(lang, Key::HbStop)),
            key(theme, "⇧X", theme.error),
            label(theme, i18n::t(lang, Key::HbForceStop)),
            key(theme, "R", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbRestart)),
            key(theme, "P", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbPause)),
            key(theme, "N", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbNew)),
            key(theme, "D", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbClone)),
            key(theme, "M", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbRename)),
            key(theme, "⇧S", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbSnapshot)),
            key(theme, "E", theme.info),
            label(theme, i18n::t(lang, Key::HbConsole)),
            key(theme, "L", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbLimits)),
            key(theme, "O", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbConfigKeys)),
            key(theme, "⇧P", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbProfiles)),
            key(theme, "⇧U", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbUnset)),
            key(theme, "F", theme.accent_quaternary),
            label(theme, i18n::t(lang, Key::HbFiles)),
            key(theme, "T", theme.accent_quaternary),
            label(theme, i18n::t(lang, Key::HbDevices)),
            key(theme, "⇧B", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbPublish)),
            key(theme, "V", theme.info),
            label(theme, i18n::t(lang, Key::HbViewLogs)),
            key(theme, "I", theme.info),
            label(theme, i18n::t(lang, Key::HbInfo)),
            key(theme, "⇧E", theme.accent_quaternary),
            label(theme, i18n::t(lang, Key::HbExport)),
            key(theme, "⇧I", theme.accent_quaternary),
            label(theme, i18n::t(lang, Key::HbImport)),
            key(theme, "/", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbFilter)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
        ],
        Tab::Snapshots => vec![
            key(theme, "⇧S", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbNew)),
            key(theme, "R", theme.warning),
            label(theme, i18n::t(lang, Key::HbRestore)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
        ],
        Tab::Images => vec![
            key(theme, "N", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbLaunch)),
            key(theme, "A", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbAlias)),
            key(theme, "W", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbDownload)),
            key(theme, "I", theme.info),
            label(theme, i18n::t(lang, Key::HbInfo)),
            key(theme, "⇧E", theme.accent_quaternary),
            label(theme, i18n::t(lang, Key::HbExport)),
            key(theme, "⇧I", theme.accent_quaternary),
            label(theme, i18n::t(lang, Key::HbImport)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
        ],
        Tab::Profiles => vec![
            key(theme, "N", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbNew)),
            key(theme, "⇧D", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbDescription)),
            key(theme, "L", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbLimits)),
            key(theme, "I", theme.info),
            label(theme, i18n::t(lang, Key::HbInfo)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
        ],
        Tab::Logs => vec![
            key(theme, "R", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbRefresh)),
            key(theme, "⇧O", theme.info),
            label(theme, i18n::t(lang, Key::HbOperations)),
            key(theme, "⇧W", theme.warning),
            label(theme, i18n::t(lang, Key::HbWarnings)),
        ],
        Tab::Network => vec![
            key(theme, "N", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbNew)),
            key(theme, "B", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbAttach)),
            key(theme, "U", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbDetach)),
            key(theme, "O", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbConfigKeys)),
            key(theme, "I", theme.info),
            label(theme, i18n::t(lang, Key::HbInfo)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
        ],
        Tab::Storage if app.storage_drill.is_some() => vec![
            key(theme, "N", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbNew)),
            key(theme, "B", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbAttach)),
            key(theme, "U", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbDetach)),
            key(theme, "M", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbRename)),
            key(theme, "O", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbConfigKeys)),
            key(theme, "I", theme.info),
            label(theme, i18n::t(lang, Key::HbInfo)),
            key(theme, "⇧S", theme.accent_quinary),
            label(theme, i18n::t(lang, Key::HbSnapshot)),
            key(theme, "⇧M", theme.accent_senary),
            label(theme, i18n::t(lang, Key::HbMoveTo)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
            key(theme, "Esc", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbBack)),
        ],
        Tab::Storage => vec![
            key(theme, "N", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbNew)),
            key(theme, "Enter", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbEnter)),
            key(theme, "I", theme.info),
            label(theme, i18n::t(lang, Key::HbInfo)),
            key(theme, i18n::t(lang, Key::DeleteKeyName), theme.error),
            label(theme, i18n::t(lang, Key::HbDelete)),
        ],
        Tab::SystemCheck => vec![
            key(theme, "R", theme.accent_secondary),
            label(theme, i18n::t(lang, Key::HbRecheck)),
            key(theme, "Enter", theme.accent_primary),
            label(theme, i18n::t(lang, Key::HbFix)),
        ],
        _ => vec![],
    });

    spans.push(key(theme, "C", theme.accent_primary));
    spans.push(label(theme, i18n::t(lang, Key::HbConfig)));
    spans.push(key(theme, "H", theme.accent_secondary));
    spans.push(label(theme, i18n::t(lang, Key::SidebarHelp)));
    spans.push(key(theme, "?", theme.accent_secondary));
    spans.push(label(theme, i18n::t(lang, Key::SidebarDocs)));
    spans.push(key(theme, "Q", theme.error));
    spans.push(label(theme, i18n::t(lang, Key::HbQuit)));

    spans
}

/// Espacio de no corte: el wrap de ratatui no parte líneas ahí, así cada
/// atajo (capuchón + acción, aunque la acción tenga varias palabras) queda
/// entero en una línea y sólo se corta entre atajos.
const NBSP: char = '\u{a0}';

fn key(theme: &Theme, text: &str, color: Color) -> Span<'static> {
    Span::styled(format!(" {text}{NBSP}"), theme.plate_style(color))
}

fn label(theme: &Theme, text: &str) -> Span<'static> {
    let glued = text.replace(' ', &NBSP.to_string());
    Span::styled(format!("{NBSP}{glued}   "), theme.label_style())
}
