use cli_command_kit::{Mode, terminal_width};
use comfy_table::{
    CellAlignment, ContentArrangement, ContentLineStyle, LineStyle, Table, TableStyle,
};
use std::io::{self, IsTerminal, Write};

fn status(
    out: &mut dyn Write,
    mode: Mode,
    human: &str,
    agent: &str,
    message: &str,
) -> io::Result<()> {
    if mode == Mode::Agent {
        writeln!(out, "{agent}: {message}")
    } else {
        writeln!(out, "[{human}] {message}")
    }
}

pub fn ok(out: &mut dyn Write, mode: Mode, message: &str) -> io::Result<()> {
    status(out, mode, "OK", "OK", message)
}

pub fn info(out: &mut dyn Write, mode: Mode, message: &str) -> io::Result<()> {
    status(out, mode, "INFO", "INFO", message)
}

pub fn error(out: &mut dyn Write, mode: Mode, message: &str) -> io::Result<()> {
    status(out, mode, "ERROR", "ERR", message)
}

const TABLE_STYLE: TableStyle = TableStyle::new()
    .top_border(LineStyle::new('┌', '─', '┬', '┐'))
    .header_lines(ContentLineStyle::new('│', '│', '│'))
    .header_separator(LineStyle::new('├', '─', '┼', '┤'))
    .content_lines(ContentLineStyle::new('│', '│', '│'))
    .bottom_border(LineStyle::new('└', '─', '┴', '┘'));

fn divider_width() -> usize {
    match terminal_width() {
        width if width > 0 && io::stdout().is_terminal() => width,
        _ => 80,
    }
}

/// Writes a titled table for people, or `key:value` lines for agents.
pub fn key_values(
    out: &mut dyn Write,
    mode: Mode,
    title: &str,
    pairs: &[(&str, String)],
) -> io::Result<()> {
    if mode == Mode::Agent {
        for (key, value) in pairs {
            writeln!(out, "{}:{value}", key.to_lowercase().replace(' ', "_"))?;
        }
        return Ok(());
    }
    let mut table = Table::new();
    table
        .load_style(TABLE_STYLE)
        .set_content_arrangement(ContentArrangement::Disabled)
        .set_header(
            ["PROPERTY", "VALUE"]
                .map(|name| comfy_table::Cell::new(name).set_alignment(CellAlignment::Center)),
        );
    for (key, value) in pairs {
        table.add_row([*key, value.as_str()]);
    }
    let width = divider_width();
    let (heavy, light) = ("=".repeat(width), "-".repeat(width));
    writeln!(out, "{heavy}\n {title}\n{light}\n{table}\n{heavy}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_and_tables_follow_the_output_mode() {
        let render = |mode| {
            let mut out = Vec::new();
            ok(&mut out, mode, "done").unwrap();
            info(&mut out, mode, "working").unwrap();
            error(&mut out, mode, "failed").unwrap();
            key_values(&mut out, mode, "Title", &[("File Size", "1 bytes".into())]).unwrap();
            String::from_utf8(out).unwrap()
        };
        assert_eq!(
            render(Mode::Agent),
            "OK: done\nINFO: working\nERR: failed\nfile_size:1 bytes\n"
        );
        let (heavy, light) = ("=".repeat(80), "-".repeat(80));
        let human = render(Mode::Human);
        let expected = format!(
            "[OK] done\n[INFO] working\n[ERROR] failed\n{heavy}\n Title\n{light}\n\
             ┌───────────┬─────────┐\n\
             │  PROPERTY │  VALUE  │\n\
             ├───────────┼─────────┤\n\
             │ File Size │ 1 bytes │\n\
             └───────────┴─────────┘\n{heavy}\n"
        );
        // A terminal running the tests supplies its own divider width.
        if !io::stdout().is_terminal() {
            assert_eq!(human, expected);
        }
    }
}
