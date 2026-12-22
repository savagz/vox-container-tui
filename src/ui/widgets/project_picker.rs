use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Row, Table},
};

use crate::app::ProjectPicker;
use crate::i18n::{self, Key, Lang};
use crate::theme::Theme;

use super::panel;

/// Selector y administración de proyectos (`F2`, desde cualquier pestaña). `active` es el
/// proyecto sobre el que está trabajando la TUI ahora.
pub fn render(
    frame: &mut Frame,
    area: Rect,
    picker: &ProjectPicker,
    active: Option<&str>,
    theme: &Theme,
    lang: Lang,
) {
    let modal = panel::centered(area, 72, 60);
    frame.render_widget(Clear, modal);

    let detail = i18n::t(lang, Key::ProjectsDetailTemplate).replacen("{}", &picker.projects.len().to_string(), 1);
    let block = panel::block(theme, i18n::t(lang, Key::ProjectsTitle), theme.accent_primary, true)
        .title_bottom(panel::readout(theme, &detail, theme.fg_muted));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let areas = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([Constraint::Min(1), Constraint::Length(2)])
        .split(inner);

    let header = Row::new([
        "",
        i18n::t(lang, Key::ColName),
        i18n::t(lang, Key::ProjectsColInstances),
        i18n::t(lang, Key::ImagesColDescription),
    ])
    .style(theme.table_header_style());

    // Ventana manual alrededor de la fila elegida, igual que en
    // `image_catalog`: `Table` sin estado siempre pinta desde la fila 0.
    let height = (areas[0].height.saturating_sub(1) as usize).max(1);
    let start = (picker.row + 1).saturating_sub(height);
    let rows = picker.projects.iter().enumerate().skip(start).take(height).map(|(i, project)| {
        let mark = if active == Some(project.name.as_str()) { "●" } else { " " };
        let row = Row::new([
            Span::styled(mark, theme.style_for_color(theme.ok)),
            Span::styled(project.name.clone(), theme.style_for_bold()),
            Span::styled(project.instance_count().to_string(), theme.readout_style()),
            Span::styled(project.description.clone(), theme.value_style()),
        ]);
        if i == picker.row { row.style(theme.selected_row_style()) } else { row }
    });
    let widths = [
        Constraint::Length(1),
        Constraint::Percentage(35),
        Constraint::Length(10),
        Constraint::Percentage(45),
    ];
    frame.render_widget(Table::new(rows, widths).header(header).column_spacing(1), areas[0]);

    let shortcut = |key: &str, color, label| {
        [
            Span::styled(format!(" {key} "), theme.plate_style(color)),
            Span::styled(format!(" {} ", i18n::t(lang, label).trim()), theme.label_style()),
        ]
    };
    let keys = vec![
        Line::from_iter(
            [shortcut("ENTER", theme.ok, Key::HbSelect), shortcut("ESC", theme.accent_tertiary, Key::Cancel)]
                .into_iter()
                .flatten(),
        ),
        Line::from_iter(
            [
                shortcut("N", theme.accent_secondary, Key::HbNew),
                shortcut("I", theme.accent_secondary, Key::HbInfo),
                shortcut("O", theme.accent_secondary, Key::HbConfigKeys),
                shortcut(i18n::t(lang, Key::DeleteKeyName), theme.error, Key::HbDelete),
            ]
            .into_iter()
            .flatten(),
        ),
    ];
    frame.render_widget(Paragraph::new(keys), areas[1]);
}
