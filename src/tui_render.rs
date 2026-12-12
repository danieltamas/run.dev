//! `rundev render-tui <dir>` (hidden): draws the dashboard from a fixed demo state on ratatui's test backend
//! and writes each frame as an SVG plus `manifest.json`. README and homepage TUI images come only from here
//! (U13), so they always show the shipped dashboard. Same input, same bytes: no clock, no PIDs, no paths.

use crate::app::{AppState, ProjectView};
use crate::core::config::ProjectConfig;
use crate::core::process::{ManagedProcess, ProcessStatus};
use anyhow::Result;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use std::fmt::Write as _;
use std::path::Path;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 32;
const CELL_W: f32 = 8.4;
const CELL_H: f32 = 18.0;
/// The footer line the frozen clock lands on: fully typed, and fit for a product page.
const FOOTER_MS: u64 = 29 * 30_000 + 29_999;

/// The same demo state as the app's renders (macos/Sources/RunDev/Store/DemoStore.swift): two projects, each with
/// `api` on `api.<domain>` and `web` on the bare domain, and harbor's `web` crashed on a taken port.
const DEMO_PROJECTS: [(&str, &str); 2] = [("harbor", "harbor.ro"), ("lumen", "lumen.ro")];
/// (service, subdomain, port)
const DEMO_SERVICES: [(&str, &str, u16); 2] = [("api", "api", 4000), ("web", "", 5173)];
const DEMO_CRASH: (&str, &str) = (
    "harbor/web",
    "Error: listen EADDRINUSE: address already in use :::5173",
);
const DEMO_CPU_PERCENT: f32 = 2.3;
const DEMO_RSS_BYTES: u64 = 182_000_000;

pub fn render(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::ui::dashboard::FROZEN_CLOCK_MS.store(FOOTER_MS, std::sync::atomic::Ordering::Relaxed);
    crate::ui::dashboard::RENDER_HTTPS.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut state = demo_state()?;
    let mut renders = vec![];
    for (screen, select) in [("dashboard", None), ("service-selected", Some(1))] {
        state.selected_service = select;
        state.recalculate_mood();
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT))?;
        terminal.draw(|f| crate::ui::render(f, &mut state))?;
        let file = format!("tui-{screen}.svg");
        std::fs::write(dir.join(&file), svg(terminal.backend().buffer()))?;
        renders.push(
            serde_json::json!({"screen": screen, "file": file, "columns": WIDTH, "rows": HEIGHT}),
        );
    }
    let manifest = serde_json::json!({"renders": renders});
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)? + "\n",
    )?;
    Ok(())
}

fn demo_state() -> Result<AppState> {
    let mut state = AppState::new(true);
    state.proxy_running = true;
    for (name, domain) in DEMO_PROJECTS {
        let mut yaml = format!("name: {name}\ndomain: {domain}\nservices:\n");
        for (service, subdomain, port) in DEMO_SERVICES {
            let _ = write!(yaml, "  {service}:\n    path: /Users/you/code/{name}/{service}\n    command: \"npm run dev\"\n    port: {port}\n    subdomain: \"{subdomain}\"\n");
        }
        let config: ProjectConfig = serde_yaml::from_str(&yaml)?;
        let processes = DEMO_SERVICES
            .iter()
            .map(|(service, _, port)| {
                let id = format!("{name}/{service}");
                let path = format!("/Users/you/code/{name}/{service}");
                let mut p = ManagedProcess::new(
                    id.clone(),
                    "npm run dev".into(),
                    path.into(),
                    *port,
                    Default::default(),
                );
                if id == DEMO_CRASH.0 {
                    p.status = ProcessStatus::Crashed {
                        exit_code: 1,
                        stderr_tail: DEMO_CRASH.1.to_string(),
                    };
                    p.last_stderr.push_back(DEMO_CRASH.1.to_string());
                } else {
                    p.status = ProcessStatus::Running;
                    p.cpu_percent = DEMO_CPU_PERCENT;
                    p.memory_bytes = DEMO_RSS_BYTES;
                    p.proxied = true;
                }
                p
            })
            .collect();
        state.projects.push(ProjectView {
            config,
            processes,
            expanded: true,
        });
    }
    Ok(state)
}

fn svg(buffer: &Buffer) -> String {
    let (w, h) = (WIDTH as f32 * CELL_W, HEIGHT as f32 * CELL_H);
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" font-family=\"SFMono-Regular, Menlo, Consolas, monospace\" font-size=\"14\">\n<rect width=\"100%\" height=\"100%\" fill=\"#0d1117\"/>\n"
    );
    for y in 0..HEIGHT {
        let ty = y as f32 * CELL_H + CELL_H * 0.75;
        for x in 0..WIDTH {
            let cell = &buffer[(x, y)];
            if let Some(bg) = rgb(cell.bg, false) {
                let _ = writeln!(out, "<rect x=\"{}\" y=\"{}\" width=\"{CELL_W}\" height=\"{CELL_H}\" fill=\"{bg}\"/>", x as f32 * CELL_W, y as f32 * CELL_H);
            }
            let symbol = cell.symbol();
            if symbol.trim().is_empty() {
                continue;
            }
            let fg = rgb(cell.fg, true).unwrap_or("#c9d1d9".into());
            let bold = if cell.modifier.contains(Modifier::BOLD) {
                " font-weight=\"bold\""
            } else {
                ""
            };
            let dim = if cell.modifier.contains(Modifier::DIM) {
                " opacity=\"0.6\""
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "<text x=\"{}\" y=\"{ty}\" fill=\"{fg}\"{bold}{dim}>{}</text>",
                x as f32 * CELL_W,
                escape(symbol)
            );
        }
    }
    out.push_str("</svg>\n");
    out
}

/// XML-escaped, with every non-ASCII character as a numeric entity so the SVG file stays plain ASCII.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_ascii() => out.push(c),
            c => {
                let _ = write!(out, "&#x{:x};", c as u32);
            }
        }
    }
    out
}

/// Terminal colors as a dark GitHub-like palette; `None` for the default (no rect, default text color).
fn rgb(color: Color, foreground: bool) -> Option<String> {
    let hex = match color {
        Color::Reset => return None,
        Color::Black => "#484f58",
        Color::Red => "#ff7b72",
        Color::Green => "#3fb950",
        Color::Yellow => "#d29922",
        Color::Blue => "#58a6ff",
        Color::Magenta => "#bc8cff",
        Color::Cyan => "#39c5cf",
        Color::Gray => "#b1bac4",
        Color::DarkGray => "#6e7681",
        Color::LightRed => "#ffa198",
        Color::LightGreen => "#56d364",
        Color::LightYellow => "#e3b341",
        Color::LightBlue => "#79c0ff",
        Color::LightMagenta => "#d2a8ff",
        Color::LightCyan => "#56d4dd",
        Color::White => {
            if foreground {
                "#f0f6fc"
            } else {
                "#30363d"
            }
        }
        Color::Rgb(r, g, b) => return Some(format!("#{r:02x}{g:02x}{b:02x}")),
        Color::Indexed(i) => return Some(format!("#{0:02x}{0:02x}{0:02x}", i)),
    };
    Some(hex.to_string())
}
