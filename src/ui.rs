use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style, Stylize},
    symbols,
    text::{Line, Span},
    widgets::{
        Axis, Block, BorderType, Borders, Cell, Chart, Clear, Dataset, Gauge, GraphType,
        LegendPosition, Paragraph, Row, Sparkline, Table, Tabs, Wrap,
    },
};

use crate::{
    app::{App, ProcessSort, Tab},
    util::{human_bytes, human_duration, human_rate, pct_color, temp_color, truncate},
};

pub fn render(f: &mut Frame<'_>, app: &mut App) {
    let area = f.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(area);

    render_tabs(f, app, chunks[0]);
    match app.tab {
        Tab::Overview => render_overview(f, app, chunks[1]),
        Tab::Fans => render_fans(f, app, chunks[1]),
        Tab::Cpu => render_cpu(f, app, chunks[1]),
        Tab::Memory => render_memory(f, app, chunks[1]),
        Tab::Disk => render_disk(f, app, chunks[1]),
        Tab::Processes => render_processes(f, app, chunks[1]),
        Tab::Temps => render_temps(f, app, chunks[1]),
        Tab::Power => render_power(f, app, chunks[1]),
    }
    render_status(f, app, chunks[2]);

    if let Some(action) = app.pending_action.clone() {
        render_action_confirm(f, area, action);
    }
    if let Some(state) = app.renice_input.clone() {
        render_renice_input(f, area, state);
    }
    if let Some(state) = app.fan_target_input.clone() {
        render_fan_target_input(f, area, state);
    }
    if let Some(d) = app.process_detail.clone() {
        render_process_detail_overlay(f, area, d);
    }
    if let Some(n) = app.network_overlay.clone() {
        render_network_overlay(f, area, n);
    }
    if app.show_help {
        render_help(f, area);
    }
}

fn render_tabs(f: &mut Frame<'_>, app: &App, area: Rect) {
    let titles: Vec<Line> = Tab::all()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            Line::from(vec![
                Span::styled(format!("[{}] ", i + 1), Style::default().fg(Color::DarkGray)),
                Span::raw(t.title()),
            ])
        })
        .collect();
    let selected = Tab::all().iter().position(|&t| t == app.tab).unwrap_or(0);
    let host = app
        .system
        .host_name
        .clone()
        .unwrap_or_else(|| "macOS".to_string());
    let title = if crate::system::is_root() {
        format!(" mac_fan_mpc — {host} [root] ")
    } else {
        format!(" mac_fan_mpc — {host} ")
    };
    let tabs = Tabs::new(titles)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(app.theme.accent_dim))
                .title(title),
        )
        .select(selected)
        .highlight_style(
            Style::default()
                .fg(app.theme.highlight_fg)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .divider(symbols::DOT);
    f.render_widget(tabs, area);
}

fn render_status(f: &mut Frame<'_>, app: &App, area: Rect) {
    let mut spans = vec![
        Span::raw(" "),
        Span::styled("q", Style::default().fg(Color::Yellow).bold()),
        Span::raw(" quit  "),
        Span::styled("Tab", Style::default().fg(Color::Yellow).bold()),
        Span::raw(" next  "),
        Span::styled("?", Style::default().fg(Color::Yellow).bold()),
        Span::raw(" help  "),
        Span::styled("e", Style::default().fg(Color::Yellow).bold()),
        Span::raw(" export  "),
        Span::styled("p", Style::default().fg(Color::Yellow).bold()),
        Span::raw(if app.paused {
            " RESUME  "
        } else {
            " pause  "
        }),
    ];
    match app.tab {
        Tab::Processes => {
            spans.extend([
                Span::styled("s", Style::default().fg(Color::Yellow).bold()),
                Span::raw(format!(" sort:{}  ", app.process_sort.label())),
                Span::styled("/", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" filter  "),
                Span::styled("t", Style::default().fg(Color::Yellow).bold()),
                Span::raw(if app.process_tree { " flat  " } else { " tree  " }),
                Span::styled("k", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" term  "),
                Span::styled("K", Style::default().fg(Color::Red).bold()),
                Span::raw(" KILL  "),
                Span::styled("z", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" stop  "),
                Span::styled("c", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" cont  "),
                Span::styled("n", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" renice  "),
                Span::styled("i", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" info  "),
                Span::styled("Space", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" pin  "),
                Span::styled("E", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" CSV  "),
            ]);
            if !app.process_filter.is_empty() || app.filter_input {
                spans.push(Span::styled(
                    format!(
                        "filter: {}{}  ",
                        app.process_filter,
                        if app.filter_input { "_" } else { "" }
                    ),
                    Style::default().fg(Color::Cyan),
                ));
            }
        }
        Tab::Power => {
            spans.extend([
                Span::styled("R", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" reset GPU peak  "),
            ]);
        }
        Tab::Disk => {
            spans.extend([
                Span::styled("N", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" connections  "),
            ]);
        }
        Tab::Fans => {
            spans.extend([
                Span::styled("a", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" auto  "),
                Span::styled("f", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" forced  "),
                Span::styled("+/-", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" ±100  "),
                Span::styled("[/]", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" ±500  "),
                Span::styled("m/n", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" max/min  "),
                Span::styled("s", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" set…  "),
                Span::styled("C", Style::default().fg(Color::Yellow).bold()),
                Span::raw(" capture  "),
            ]);
        }
        _ => {}
    }
    if let Some(s) = app.status() {
        spans.push(Span::styled(
            format!("• {s}"),
            Style::default().fg(Color::Magenta).bold(),
        ));
    }
    let p = Paragraph::new(Line::from(spans)).style(Style::default().bg(Color::Black));
    f.render_widget(p, area);
}

// ---------- Overview ----------

fn render_overview(f: &mut Frame<'_>, app: &App, area: Rect) {
    let alerts = collect_alerts(app);
    let alert_height = if alerts.is_empty() { 0 } else { 3 };
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(alert_height),
            Constraint::Length(7),
            Constraint::Length(8),
            Constraint::Min(6),
        ])
        .split(area);

    if !alerts.is_empty() {
        let lines: Vec<Line> = alerts
            .iter()
            .map(|a| {
                Line::from(vec![Span::styled(
                    format!(" ⚠ {a}"),
                    Style::default()
                        .fg(Color::Red)
                        .add_modifier(Modifier::BOLD),
                )])
            })
            .collect();
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Double)
            .border_style(Style::default().fg(Color::Red))
            .title(" ALERTS ");
        f.render_widget(Paragraph::new(lines).block(block), outer[0]);
    }

    render_overview_header(f, app, outer[1]);

    let mid = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(outer[2]);
    render_overview_cpu(f, app, mid[0]);
    render_overview_memory(f, app, mid[1]);

    let bot = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(outer[3]);
    render_overview_fans(f, app, bot[0]);
    render_overview_temps(f, app, bot[1]);
}

fn collect_alerts(app: &App) -> Vec<String> {
    let mut out = Vec::new();
    let cpu = app.system.global_cpu();
    if cpu >= app.alert_cpu {
        out.push(format!(
            "CPU at {cpu:.1}% (threshold {:.0}%)",
            app.alert_cpu
        ));
    }
    let hottest = app
        .temps
        .iter()
        .max_by(|a, b| {
            a.celsius
                .partial_cmp(&b.celsius)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    if let Some(h) = hottest
        && h.celsius >= app.alert_temp {
            out.push(format!(
                "{} at {:.1}°C (threshold {:.0}°C)",
                h.label, h.celsius, app.alert_temp
            ));
        }
    out
}

fn render_overview_header(f: &mut Frame<'_>, app: &App, area: Rect) {
    let s = &app.system;
    let (l1, l5, l15) = s.load_average();
    let gpu_util = app
        .gpu
        .as_ref()
        .and_then(|g| g.device_util)
        .map(|v| format!("{v:.0}%"))
        .unwrap_or_else(|| "n/a".into());
    let battery_str = app.battery.as_ref().map(|b| {
        if let Some(pct) = b.charge_pct {
            let state = b.state.clone().unwrap_or_default();
            let time = b
                .time_remaining
                .clone()
                .map(|t| format!(" ({t})"))
                .unwrap_or_default();
            format!("{pct:.0}% {state}{time}")
        } else {
            b.source.clone().unwrap_or_else(|| "n/a".into())
        }
    });
    let lines = vec![
        Line::from(vec![
            Span::styled("Host    ", Style::default().fg(Color::DarkGray)),
            Span::raw(s.host_name.clone().unwrap_or_default()),
            Span::raw("   "),
            Span::styled("OS  ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!(
                "{} {}",
                s.os_name.clone().unwrap_or_default(),
                s.os_version.clone().unwrap_or_default()
            )),
            Span::raw("   "),
            Span::styled("Kernel ", Style::default().fg(Color::DarkGray)),
            Span::raw(s.kernel_version.clone().unwrap_or_default()),
        ]),
        Line::from(vec![
            Span::styled("CPU     ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!(
                "{} ({} logical / {} physical)",
                s.cpu_brand, s.logical_core_count, s.physical_core_count
            )),
        ]),
        Line::from(vec![
            Span::styled("Uptime  ", Style::default().fg(Color::DarkGray)),
            Span::raw(human_duration(s.uptime_secs())),
            Span::raw("   "),
            Span::styled("Procs ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{}", s.process_count())),
            Span::raw("   "),
            Span::styled("Load ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{l1:.2} {l5:.2} {l15:.2}")),
            Span::raw("   "),
            Span::styled("GPU ", Style::default().fg(Color::DarkGray)),
            Span::raw(gpu_util),
        ]),
        Line::from(vec![
            Span::styled("SMC     ", Style::default().fg(Color::DarkGray)),
            match (&app.smc, &app.smc_error) {
                (Some(_), _) => {
                    let root = crate::system::is_root();
                    Span::styled(
                        if root {
                            "connected (root)".to_string()
                        } else {
                            "connected (read-only, run with sudo to write fans)".to_string()
                        },
                        Style::default().fg(if root { Color::Green } else { Color::Yellow }),
                    )
                }
                (None, Some(e)) => {
                    Span::styled(format!("unavailable: {e}"), Style::default().fg(Color::Red))
                }
                (None, None) => Span::styled("not opened", Style::default().fg(Color::Yellow)),
            },
            Span::raw("   "),
            Span::styled("Power ", Style::default().fg(Color::DarkGray)),
            Span::raw(format_power(&app.power)),
            Span::raw("   "),
            Span::styled("Battery ", Style::default().fg(Color::DarkGray)),
            Span::raw(battery_str.unwrap_or_else(|| "n/a".into())),
        ]),
    ];
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" System ");
    let p = Paragraph::new(lines).block(block);
    f.render_widget(p, area);
}

fn render_overview_cpu(f: &mut Frame<'_>, app: &App, area: Rect) {
    let cpu = app.system.global_cpu();
    let inner = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(area);
    let gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" CPU "),
        )
        .gauge_style(Style::default().fg(pct_color(cpu)))
        .ratio((cpu as f64 / 100.0).clamp(0.0, 1.0))
        .label(format!("{cpu:.1}%"));
    f.render_widget(gauge, inner[0]);
    let spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" CPU history "),
        )
        .data(hist_u64(&app.history_cpu, 100.0))
        .max(100)
        .style(Style::default().fg(app.theme.chart_cpu));
    f.render_widget(spark, inner[1]);
}

fn render_overview_memory(f: &mut Frame<'_>, app: &App, area: Rect) {
    let mem = app.system.memory_used_pct();
    let inner = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(area);
    let gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Memory "),
        )
        .gauge_style(Style::default().fg(pct_color(mem)))
        .ratio((mem as f64 / 100.0).clamp(0.0, 1.0))
        .label(format!(
            "{:.1}%  {} / {}",
            mem,
            human_bytes(app.system.memory_used()),
            human_bytes(app.system.memory_total())
        ));
    f.render_widget(gauge, inner[0]);
    let spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Memory history "),
        )
        .data(hist_u64(&app.history_mem, 100.0))
        .max(100)
        .style(Style::default().fg(app.theme.chart_mem));
    f.render_widget(spark, inner[1]);
}

fn render_overview_fans(f: &mut Frame<'_>, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Fans ");
    if app.fans.is_empty() {
        f.render_widget(
            Paragraph::new(if let Some(e) = &app.smc_error {
                Line::from(vec![Span::styled(
                    format!("SMC unavailable: {e}"),
                    Style::default().fg(Color::Red),
                )])
            } else {
                Line::from("No fans reported (this Mac may be fanless).")
            })
            .block(block)
            .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    let inner_area = block.inner(area);
    f.render_widget(block, area);
    let constraints: Vec<Constraint> = app
        .fans
        .iter()
        .map(|_| Constraint::Length(2))
        .collect();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(inner_area);
    for (row, fan) in rows.iter().zip(app.fans.iter()) {
        let max = fan.max.unwrap_or(6000.0).max(1.0);
        let actual = fan.actual.unwrap_or(0.0);
        let ratio = (actual / max).clamp(0.0, 1.0) as f64;
        let mode_label = fan.mode.map(|m| if m == 0 { "auto" } else { "FORCED" }).unwrap_or("?");
        let label = format!(
            "F{} {} {:.0} rpm / {:.0} max ({})",
            fan.index,
            fan.name.clone().unwrap_or_default(),
            actual,
            max,
            mode_label
        );
        let g = Gauge::default()
            .ratio(ratio)
            .label(label)
            .gauge_style(Style::default().fg(fan_color(actual, max)));
        f.render_widget(g, *row);
    }
}

fn render_overview_temps(f: &mut Frame<'_>, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Temperatures ");
    if app.temps.is_empty() {
        let msg = if app.smc.is_none() {
            "SMC not connected"
        } else {
            "No temperature keys returned a value on this Mac"
        };
        f.render_widget(Paragraph::new(msg).block(block), area);
        return;
    }
    let mut sorted = app.temps.clone();
    sorted.sort_by(|a, b| {
        b.celsius
            .partial_cmp(&a.celsius)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let rows: Vec<Row> = sorted
        .iter()
        .take(((area.height as usize).saturating_sub(2)).max(1))
        .map(|t| {
            Row::new(vec![
                Cell::from(t.key.clone()),
                Cell::from(t.label.clone()),
                Cell::from(format!("{:.1}°C", t.celsius))
                    .style(Style::default().fg(temp_color(t.celsius))),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Min(10),
            Constraint::Length(8),
        ],
    )
    .header(
        Row::new(vec!["Key", "Sensor", "Temp"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(block);
    f.render_widget(table, area);
}

// ---------- Fans tab ----------

fn render_fans(f: &mut Frame<'_>, app: &mut App, area: Rect) {
    if app.fans.is_empty() {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(" Fans ");
        let body = if let Some(e) = &app.smc_error {
            format!(
                "SMC not available: {e}\n\nFan control needs the AppleSMC user-client. \
                 On a fanless Mac this section will be empty."
            )
        } else {
            "No fans reported by SMC. This Mac may be fanless.".to_string()
        };
        f.render_widget(Paragraph::new(body).block(block).wrap(Wrap { trim: true }), area);
        return;
    }

    // Stack: optional non-root warning, fan table, history chart.
    let root = crate::system::is_root();
    let warn_height = if root { 0 } else { 3 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(warn_height),
            Constraint::Min(6),
            Constraint::Length(8),
        ])
        .split(area);
    if !root {
        let banner = Paragraph::new(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                "running as non-root",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" — fan writes will fail. Restart with `sudo mac_fan_mpc` to apply changes."),
        ]))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Yellow))
                .title(" Privilege "),
        );
        f.render_widget(banner, chunks[0]);
    }
    let chunks = [chunks[1], chunks[2]];

    let selected = app.fan_selected.min(app.fans.len() - 1);
    app.fan_selected = selected;

    // Manual row layout so we can embed a per-fan sparkline column.
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Fans (↑/↓ select) ");
    let inner = block.inner(chunks[0]);
    f.render_widget(block, chunks[0]);
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(inner);
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            format!("{:<4}", "Fan"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:<14}", "Name"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>8}", "Actual"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>8}", "Target"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>7}", "Min"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>7}", "Max"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>7}", "Mode"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled("Recent", Style::default().add_modifier(Modifier::BOLD)),
    ]));
    f.render_widget(header, split[0]);
    let visible = (split[1].height as usize).min(app.fans.len());
    if visible == 0 {
        return;
    }
    let row_constraints: Vec<Constraint> = (0..visible).map(|_| Constraint::Length(1)).collect();
    let row_areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints(row_constraints)
        .split(split[1]);
    for (i, fan) in app.fans.iter().take(visible).enumerate() {
        let actual = fan.actual.map(|v| format!("{v:.0}")).unwrap_or("—".into());
        let target = fan.target.map(|v| format!("{v:.0}")).unwrap_or("—".into());
        let min = fan.min.map(|v| format!("{v:.0}")).unwrap_or("—".into());
        let max = fan.max.map(|v| format!("{v:.0}")).unwrap_or("—".into());
        let mode_lbl = fan
            .mode
            .map(|m| if m == 0 { "auto" } else { "forced" })
            .unwrap_or("?");
        let mode_style = if fan.mode == Some(1) {
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Green)
        };
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(4),
                Constraint::Length(14),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Min(8),
            ])
            .split(row_areas[i]);
        let row_style = if i == selected {
            Style::default()
                .bg(app.theme.selected_bg)
                .fg(app.theme.selected_fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        let line_widget = |t: String| Paragraph::new(t).style(row_style);
        f.render_widget(line_widget(format!("F{}", fan.index)), cols[0]);
        f.render_widget(line_widget(fan.name.clone().unwrap_or_default()), cols[1]);
        f.render_widget(line_widget(format!("{:>8}", actual)), cols[2]);
        f.render_widget(line_widget(format!("{:>8}", target)), cols[3]);
        f.render_widget(line_widget(format!("{:>7}", min)), cols[4]);
        f.render_widget(line_widget(format!("{:>7}", max)), cols[5]);
        f.render_widget(
            Paragraph::new(format!("{:>7}", mode_lbl)).style(mode_style),
            cols[6],
        );
        if let Some(hist) = app.history_fan.get(i) {
            let local_max = hist.iter().copied().fold(1.0f32, f32::max).max(1.0);
            let scaled: Vec<f32> = hist.iter().map(|v| v / local_max * 100.0).collect();
            let spark = Sparkline::default()
                .data(hist_u64(&scaled, 100.0))
                .max(100)
                .style(Style::default().fg(fan_color(
                    fan.actual.unwrap_or(0.0),
                    fan.max.unwrap_or(local_max),
                )));
            f.render_widget(spark, cols[7]);
        }
    }

    // History chart for selected fan
    if let Some(history) = app.history_fan.get(selected) {
        let data: Vec<(f64, f64)> = history
            .iter()
            .enumerate()
            .map(|(i, v)| (i as f64, *v as f64))
            .collect();
        let max_rpm = app
            .fans
            .get(selected)
            .and_then(|f| f.max)
            .unwrap_or(6000.0)
            .max(1000.0) as f64;
        let dataset = Dataset::default()
            .name("RPM")
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(app.theme.chart_fan))
            .data(&data);
        let x_max = data.last().map(|(x, _)| *x).unwrap_or(1.0).max(1.0);
        let chart = Chart::new(vec![dataset])
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(format!(" Fan F{} history ", app.fans[selected].index)),
            )
            .x_axis(Axis::default().bounds([0.0, x_max]))
            .y_axis(
                Axis::default()
                    .bounds([0.0, max_rpm])
                    .labels(vec![
                        Span::raw("0"),
                        Span::raw(format!("{:.0}", max_rpm / 2.0)),
                        Span::raw(format!("{max_rpm:.0}")),
                    ]),
            )
            .legend_position(Some(LegendPosition::TopRight));
        f.render_widget(chart, chunks[1]);
    }
}

fn fan_color(actual: f32, max: f32) -> Color {
    let pct = if max > 0.0 { actual / max * 100.0 } else { 0.0 };
    pct_color(pct)
}

// ---------- CPU tab ----------

fn render_cpu(f: &mut Frame<'_>, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(4),
            Constraint::Min(8),
            Constraint::Length(8),
        ])
        .split(area);

    let cpu = app.system.global_cpu();
    let gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(format!(" Global CPU — {}", app.system.cpu_brand)),
        )
        .gauge_style(Style::default().fg(pct_color(cpu)))
        .ratio((cpu as f64 / 100.0).clamp(0.0, 1.0))
        .label(format!("{cpu:.1}%"));
    f.render_widget(gauge, chunks[0]);

    render_gpu_block(f, app, chunks[1]);

    let per = app.system.per_cpu();
    let freqs = app.system.cpu_freqs_mhz();
    let cores = per.len();
    let clusters: Vec<crate::system::CpuCluster> = if app.cpu_clusters.is_empty() {
        vec![crate::system::CpuCluster {
            label: format!("Cores ({cores})"),
            start: 0,
            count: cores,
        }]
    } else {
        app.cpu_clusters.clone()
    };
    let cluster_areas = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(
            clusters
                .iter()
                .map(|c| Constraint::Ratio(c.count as u32, cores.max(1) as u32))
                .collect::<Vec<_>>(),
        )
        .split(chunks[2]);
    for (cluster, area) in clusters.iter().zip(cluster_areas.iter()) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(app.theme.accent_dim))
            .title(format!(" {} ", cluster.label));
        let inner = block.inner(*area);
        f.render_widget(block, *area);
        let row_constraints: Vec<Constraint> = (0..cluster.count)
            .map(|_| Constraint::Length(1))
            .collect();
        if row_constraints.is_empty() {
            continue;
        }
        let row_areas = Layout::default()
            .direction(Direction::Vertical)
            .constraints(row_constraints)
            .split(inner);
        for offset in 0..cluster.count {
            let idx = cluster.start + offset;
            if idx >= cores {
                break;
            }
            let usage = per[idx];
            let freq = freqs.get(idx).copied().unwrap_or(0);
            let parts = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
                .split(row_areas[offset]);
            let g = Gauge::default()
                .ratio((usage as f64 / 100.0).clamp(0.0, 1.0))
                .gauge_style(Style::default().fg(pct_color(usage)))
                .label(format!("c{idx:02} {usage:5.1}%  {freq:>5} MHz"));
            f.render_widget(g, parts[0]);
            let hist = app
                .history_cpu_per_core
                .get(idx)
                .cloned()
                .unwrap_or_default();
            let spark = Sparkline::default()
                .data(hist_u64(&hist, 100.0))
                .max(100)
                .style(Style::default().fg(pct_color(usage)));
            f.render_widget(spark, parts[1]);
        }
    }

    let to_xy = |h: &[f32]| -> Vec<(f64, f64)> {
        h.iter()
            .enumerate()
            .map(|(i, v)| (i as f64, *v as f64))
            .collect()
    };
    let cpu_data = to_xy(&app.history_cpu);
    let gpu_data = to_xy(&app.history_gpu);
    let x_max = cpu_data.last().map(|(x, _)| *x).unwrap_or(1.0).max(1.0);
    let mut datasets: Vec<Dataset> = vec![
        Dataset::default()
            .name("CPU%")
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(app.theme.chart_cpu))
            .data(&cpu_data),
        Dataset::default()
            .name("GPU%")
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(app.theme.chart_gpu))
            .data(&gpu_data),
    ];
    // Per-cluster averages (P-cluster / E-cluster on Apple Silicon).
    // Allocate xy data lazily so the lifetimes outlast the Chart construction.
    let cluster_xy: Vec<Vec<(f64, f64)>> = app
        .history_cpu_per_cluster
        .iter()
        .map(|h| to_xy(h))
        .collect();
    let cluster_colors = [Color::Yellow, Color::Green, Color::Blue, Color::Red];
    for (i, (cluster, data)) in app
        .cpu_clusters
        .iter()
        .zip(cluster_xy.iter())
        .enumerate()
    {
        let short = cluster
            .label
            .split_whitespace()
            .next()
            .unwrap_or(&cluster.label);
        let color = cluster_colors[i % cluster_colors.len()];
        datasets.push(
            Dataset::default()
                .name(format!("{short}%"))
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::default().fg(color))
                .data(data),
        );
    }
    let chart = Chart::new(datasets)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" CPU / GPU / cluster history "),
        )
        .x_axis(Axis::default().bounds([0.0, x_max]))
        .y_axis(
            Axis::default()
                .bounds([0.0, 100.0])
                .labels(vec![Span::raw("0"), Span::raw("50"), Span::raw("100")]),
        )
        .legend_position(Some(LegendPosition::TopRight));
    f.render_widget(chart, chunks[3]);
}

fn render_gpu_block(f: &mut Frame<'_>, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" GPU ");
    if let Some(g) = &app.gpu {
        let dev = g.device_util.unwrap_or(0.0);
        let rend = g.renderer_util.unwrap_or(0.0);
        let tile = g.tiler_util.unwrap_or(0.0);
        let mem_use = g
            .in_use_bytes
            .map(human_bytes)
            .unwrap_or_else(|| "—".into());
        let mem_alloc = g
            .allocated_bytes
            .map(human_bytes)
            .unwrap_or_else(|| "—".into());
        let gauge = Gauge::default()
            .block(block)
            .gauge_style(Style::default().fg(pct_color(dev)))
            .ratio((dev as f64 / 100.0).clamp(0.0, 1.0))
            .label(format!(
                "device {dev:.0}%  renderer {rend:.0}%  tiler {tile:.0}%   mem {mem_use} / {mem_alloc}"
            ));
        f.render_widget(gauge, area);
    } else {
        f.render_widget(
            Paragraph::new("GPU stats unavailable (no IOAccelerator)")
                .block(block),
            area,
        );
    }
}

// ---------- Memory tab ----------

fn render_memory(f: &mut Frame<'_>, app: &App, area: Rect) {
    let s = &app.system;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Length(4),
            Constraint::Length(4),
            Constraint::Length(10),
            Constraint::Min(6),
        ])
        .split(area);

    let mem_pct = s.memory_used_pct();
    let mem_g = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" RAM "),
        )
        .gauge_style(Style::default().fg(pct_color(mem_pct)))
        .ratio((mem_pct as f64 / 100.0).clamp(0.0, 1.0))
        .label(format!(
            "{:.1}%  used {}  available {}  total {}",
            mem_pct,
            human_bytes(s.memory_used()),
            human_bytes(s.memory_available()),
            human_bytes(s.memory_total())
        ));
    f.render_widget(mem_g, chunks[0]);

    let swap_pct = s.swap_used_pct();
    let swap_g = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Swap "),
        )
        .gauge_style(Style::default().fg(pct_color(swap_pct)))
        .ratio((swap_pct as f64 / 100.0).clamp(0.0, 1.0))
        .label(format!(
            "{:.1}%  used {}  total {}",
            swap_pct,
            human_bytes(s.swap_used()),
            human_bytes(s.swap_total())
        ));
    f.render_widget(swap_g, chunks[1]);

    let wired = app
        .vm_stats
        .as_ref()
        .map(|v| v.wired_bytes())
        .map(human_bytes)
        .unwrap_or_else(|| "—".into());
    let compressed = app
        .vm_stats
        .as_ref()
        .map(|v| v.compressed_bytes())
        .map(human_bytes)
        .unwrap_or_else(|| "—".into());
    let rates = app.paging_per_sec;
    let lines = vec![
        Line::from(format!("free        {}", human_bytes(s.memory_free()))),
        Line::from(format!("available   {}", human_bytes(s.memory_available()))),
        Line::from(format!("used        {}", human_bytes(s.memory_used()))),
        Line::from(format!(
            "wired       {wired}    compressed   {compressed}"
        )),
        Line::from(format!("total       {}", human_bytes(s.memory_total()))),
        Line::from(format!(
            "swap used   {}  / {}",
            human_bytes(s.swap_used()),
            human_bytes(s.swap_total())
        )),
        Line::from(vec![
            Span::raw("paging      "),
            Span::raw(format!(
                "in {:.0}/s   out {:.0}/s   swap-in {:.0}/s   swap-out {:.0}/s",
                rates.pageins, rates.pageouts, rates.swapins, rates.swapouts
            )),
        ]),
        Line::from({
            let (label, color) = match app.pressure {
                Some((1, label)) => (format!("normal ({label})"), Color::Green),
                Some((2, label)) => (format!("WARN ({label})"), Color::Yellow),
                Some((4, label)) => (format!("CRITICAL ({label})"), Color::Red),
                Some((n, label)) => (format!("{label} (raw {n})"), Color::DarkGray),
                None => ("n/a".to_string(), Color::DarkGray),
            };
            vec![
                Span::raw("pressure    "),
                Span::styled(label, Style::default().fg(color).add_modifier(Modifier::BOLD)),
            ]
        }),
    ];
    let p = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(" Detail "),
    );
    f.render_widget(p, chunks[3]);

    render_memory_breakdown(f, app, chunks[2]);

    let data: Vec<(f64, f64)> = app
        .history_mem
        .iter()
        .enumerate()
        .map(|(i, v)| (i as f64, *v as f64))
        .collect();
    let x_max = data.last().map(|(x, _)| *x).unwrap_or(1.0).max(1.0);
    let dataset = Dataset::default()
        .name("RAM%")
        .marker(symbols::Marker::Braille)
        .graph_type(GraphType::Line)
        .style(Style::default().fg(app.theme.chart_mem))
        .data(&data);
    let chart = Chart::new(vec![dataset])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Memory history "),
        )
        .x_axis(Axis::default().bounds([0.0, x_max]))
        .y_axis(
            Axis::default()
                .bounds([0.0, 100.0])
                .labels(vec![Span::raw("0"), Span::raw("50"), Span::raw("100")]),
        );
    f.render_widget(chart, chunks[4]);
}

fn render_memory_breakdown(f: &mut Frame<'_>, app: &App, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Breakdown ");
    let inner = block.inner(area);
    f.render_widget(block, area);
    let Some(vm) = app.vm_stats.as_ref() else {
        f.render_widget(
            Paragraph::new("vm_stat unavailable on this system"),
            inner,
        );
        return;
    };
    let page = vm.page_size_bytes.max(1);
    let segments: Vec<(&str, u64, Color)> = vec![
        ("wired", vm.wired_pages * page, Color::Red),
        ("active", vm.active_pages * page, Color::Yellow),
        ("inactive", vm.inactive_pages * page, Color::Cyan),
        ("compressed", vm.compressed_pages * page, Color::Magenta),
        ("free", vm.free_pages * page, Color::Green),
    ];
    let total: u64 = segments.iter().map(|(_, b, _)| *b).sum();
    if total == 0 {
        return;
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    // Top row: stacked bar split by relative size.
    let constraints: Vec<Constraint> = segments
        .iter()
        .map(|(_, b, _)| {
            let n = (*b as u128 * 10_000 / total as u128) as u32;
            Constraint::Ratio(n.max(1), 10_000)
        })
        .collect();
    let bar_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(constraints)
        .split(rows[0]);
    for (i, (_, _, color)) in segments.iter().enumerate() {
        let block = Block::default().style(Style::default().bg(*color));
        f.render_widget(block, bar_cols[i]);
    }

    // Bottom row: legend with colored swatches and byte values.
    let legend_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(vec![Constraint::Ratio(1, segments.len() as u32); segments.len()])
        .split(rows[1]);
    for (i, (label, bytes, color)) in segments.iter().enumerate() {
        let pct = *bytes as f64 / total as f64 * 100.0;
        let span = Line::from(vec![
            Span::styled("■ ", Style::default().fg(*color)),
            Span::styled(label.to_string(), Style::default().add_modifier(Modifier::BOLD)),
            Span::raw("  "),
            Span::raw(human_bytes(*bytes)),
            Span::raw(format!("  ({pct:.1}%)")),
        ]);
        f.render_widget(Paragraph::new(span), legend_cols[i]);
    }
}

// ---------- Disk / Net tab ----------

fn render_disk(f: &mut Frame<'_>, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(area);

    let disks = app.system.disks();
    let disk_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Disks ");
    let disk_area = disk_block.inner(chunks[0]);
    f.render_widget(disk_block, chunks[0]);
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(disk_area);
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            format!("{:<22}", "Mount"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:<7}", "FS"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>10}", "Used"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>10}", "Total"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>6}", "Pct"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>11}", "Read/s"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("{:>11}", "Write/s"),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled("Recent IO", Style::default().add_modifier(Modifier::BOLD)),
    ]));
    f.render_widget(header, split[0]);
    let visible = (split[1].height as usize).min(disks.len());
    if visible == 0 {
        return;
    }
    let row_constraints: Vec<Constraint> = (0..visible).map(|_| Constraint::Length(1)).collect();
    let row_areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints(row_constraints)
        .split(split[1]);
    for (i, d) in disks.iter().take(visible).enumerate() {
        let used = d.total.saturating_sub(d.available);
        let pct = if d.total > 0 {
            used as f32 / d.total as f32 * 100.0
        } else {
            0.0
        };
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(22),
                Constraint::Length(7),
                Constraint::Length(10),
                Constraint::Length(12),
                Constraint::Length(8),
                Constraint::Length(13),
                Constraint::Length(13),
                Constraint::Min(8),
            ])
            .split(row_areas[i]);
        f.render_widget(Paragraph::new(truncate(&d.mount, 21)), cols[0]);
        f.render_widget(Paragraph::new(d.fs.clone()), cols[1]);
        f.render_widget(Paragraph::new(format!("{:>10}", human_bytes(used))), cols[2]);
        f.render_widget(
            Paragraph::new(format!("{:>10}", human_bytes(d.total))),
            cols[3],
        );
        f.render_widget(
            Paragraph::new(format!("{:>6.1}%", pct))
                .style(Style::default().fg(pct_color(pct))),
            cols[4],
        );
        f.render_widget(
            Paragraph::new(format!("{:>11}", human_rate(d.read_bytes_per_sec))),
            cols[5],
        );
        f.render_widget(
            Paragraph::new(format!("{:>11}", human_rate(d.write_bytes_per_sec))),
            cols[6],
        );
        if let Some((r_hist, w_hist)) = app.history_disk.get(&d.mount) {
            let max = r_hist
                .iter()
                .chain(w_hist.iter())
                .copied()
                .fold(1.0f32, f32::max);
            let scaled: Vec<f32> = r_hist
                .iter()
                .zip(w_hist.iter())
                .map(|(r, w)| (*r + *w) / max * 100.0)
                .collect();
            let spark = Sparkline::default()
                .data(hist_u64(&scaled, 100.0))
                .max(100)
                .style(Style::default().fg(app.theme.chart_mem));
            f.render_widget(spark, cols[7]);
        }
    }

    let mut nets = app.system.networks();
    // Sort by recent activity so busy interfaces float to the top.
    nets.sort_by(|a, b| (b.rx_per_sec + b.tx_per_sec).cmp(&(a.rx_per_sec + a.tx_per_sec)));

    let net_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Network ");
    let net_area = net_block.inner(chunks[1]);
    f.render_widget(net_block, chunks[1]);

    let header_row = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(0)])
        .split(net_area);
    let header = Paragraph::new(Line::from(vec![
        Span::styled("Interface       ", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled("Rx/s        ", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled("Tx/s        ", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled("Rx total    ", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled("Tx total    ", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled("Recent activity", Style::default().add_modifier(Modifier::BOLD)),
    ]));
    f.render_widget(header, header_row[0]);

    let visible_rows = (header_row[1].height as usize).min(nets.len());
    if visible_rows == 0 {
        return;
    }
    let row_constraints: Vec<Constraint> = (0..visible_rows).map(|_| Constraint::Length(1)).collect();
    let row_areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints(row_constraints)
        .split(header_row[1]);
    for (idx, n) in nets.iter().take(visible_rows).enumerate() {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(16),
                Constraint::Length(12),
                Constraint::Length(12),
                Constraint::Length(12),
                Constraint::Length(12),
                Constraint::Min(8),
            ])
            .split(row_areas[idx]);
        f.render_widget(Paragraph::new(truncate(&n.name, 15)), cols[0]);
        f.render_widget(Paragraph::new(human_rate(n.rx_per_sec)), cols[1]);
        f.render_widget(Paragraph::new(human_rate(n.tx_per_sec)), cols[2]);
        f.render_widget(Paragraph::new(human_bytes(n.rx_total)), cols[3]);
        f.render_widget(Paragraph::new(human_bytes(n.tx_total)), cols[4]);
        if let Some((rx_hist, tx_hist)) = app.history_net.get(&n.name) {
            // Combine rx + tx peaks for the sparkline.
            let max = rx_hist
                .iter()
                .chain(tx_hist.iter())
                .copied()
                .fold(1.0f32, f32::max);
            let scaled: Vec<f32> = rx_hist
                .iter()
                .zip(tx_hist.iter())
                .map(|(r, t)| (*r + *t) / max * 100.0)
                .collect();
            let spark = Sparkline::default()
                .data(hist_u64(&scaled, 100.0))
                .max(100)
                .style(Style::default().fg(app.theme.chart_fan));
            f.render_widget(spark, cols[5]);
        }
    }
}

// ---------- Processes tab ----------

fn render_processes(f: &mut Frame<'_>, app: &mut App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(5), Constraint::Length(5)])
        .split(area);
    // Build the filtered+sorted process list once per frame and share it
    // between the table and the detail footer instead of recomputing twice.
    let rows_full = app.process_rows();
    crate::app::reconcile_selected_pid(app, &rows_full);
    render_process_table(f, app, chunks[0], &rows_full);
    render_process_detail(f, app, chunks[1], &rows_full);
}

fn render_process_table(
    f: &mut Frame<'_>,
    app: &mut App,
    area: Rect,
    rows_full: &[(crate::system::ProcessRow, usize)],
) {
    let total = rows_full.len();
    let visible = (area.height as usize).saturating_sub(3).max(1);
    if app.process_selected >= total && total > 0 {
        app.process_selected = total - 1;
    }
    if app.process_selected < app.process_scroll {
        app.process_scroll = app.process_selected;
    } else if app.process_selected >= app.process_scroll + visible {
        app.process_scroll = app.process_selected + 1 - visible;
    }
    let rows: Vec<Row> = rows_full
        .iter()
        .enumerate()
        .skip(app.process_scroll)
        .take(visible)
        .map(|(i, (p, depth))| {
            let style = if i == app.process_selected {
                Style::default()
                    .bg(app.theme.selected_bg)
                    .fg(app.theme.selected_fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let prefix = if *depth > 0 {
                "  ".repeat(depth - 1) + "└ "
            } else if app.pinned_pids.contains(&p.pid) {
                "★ ".to_string()
            } else {
                String::new()
            };
            let truncated = truncate(&format!("{prefix}{}", p.name), 48);
            let name_cell = highlighted_name_cell(&truncated, &app.process_filter);
            Row::new(vec![
                Cell::from(format!("{}", p.pid)),
                Cell::from(p.user.clone().unwrap_or_default()),
                Cell::from(p.status.clone()),
                Cell::from(format!("{:.1}", p.cpu))
                    .style(Style::default().fg(pct_color(p.cpu))),
                Cell::from(human_bytes(p.memory)),
                Cell::from(human_rate(p.disk_read)),
                Cell::from(human_rate(p.disk_write)),
                name_cell,
            ])
            .style(style)
        })
        .collect();
    let pinned = app.pinned_pids.len();
    let pinned_str = if pinned > 0 {
        format!(" — {pinned} pinned")
    } else {
        String::new()
    };
    let title = format!(
        " Processes — {} shown / {} total{} — sort:{}{} ",
        rows_full.len(),
        app.system.process_count(),
        pinned_str,
        app.process_sort.label(),
        if app.process_tree { " — tree" } else { "" }
    );
    let header_style = |c: &str, current: ProcessSort, this: ProcessSort| -> Cell {
        if current == this {
            Cell::from(format!("▼ {c}")).style(
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Cell::from(c.to_string()).style(Style::default().add_modifier(Modifier::BOLD))
        }
    };
    let header = Row::new(vec![
        header_style("PID", app.process_sort, ProcessSort::Pid),
        Cell::from("USER").style(Style::default().add_modifier(Modifier::BOLD)),
        Cell::from("STATE").style(Style::default().add_modifier(Modifier::BOLD)),
        header_style("CPU%", app.process_sort, ProcessSort::Cpu),
        header_style("MEM", app.process_sort, ProcessSort::Memory),
        header_style("R/s", app.process_sort, ProcessSort::DiskRead),
        header_style("W/s", app.process_sort, ProcessSort::DiskWrite),
        header_style("NAME", app.process_sort, ProcessSort::Name),
    ]);
    let table = Table::new(
        rows,
        [
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(9),
            Constraint::Length(7),
            Constraint::Length(10),
            Constraint::Length(11),
            Constraint::Length(11),
            Constraint::Min(20),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(title),
    );
    f.render_widget(table, area);
}

fn render_process_detail(
    f: &mut Frame<'_>,
    app: &App,
    area: Rect,
    rows_full: &[(crate::system::ProcessRow, usize)],
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Selected process ");
    if rows_full.is_empty() {
        f.render_widget(Paragraph::new("(no process)").block(block), area);
        return;
    }
    let idx = app.process_selected.min(rows_full.len() - 1);
    let p = &rows_full[idx].0;
    let cmd = if p.cmd.is_empty() { p.name.clone() } else { p.cmd.clone() };
    let lines = vec![
        Line::from(vec![
            Span::styled("PID ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{}", p.pid)),
            Span::raw("   "),
            Span::styled("USER ", Style::default().fg(Color::DarkGray)),
            Span::raw(p.user.clone().unwrap_or_default()),
            Span::raw("   "),
            Span::styled("STATE ", Style::default().fg(Color::DarkGray)),
            Span::raw(p.status.clone()),
            Span::raw("   "),
            Span::styled("CPU ", Style::default().fg(Color::DarkGray)),
            Span::styled(format!("{:.1}%", p.cpu), Style::default().fg(pct_color(p.cpu))),
            Span::raw("   "),
            Span::styled("MEM ", Style::default().fg(Color::DarkGray)),
            Span::raw(human_bytes(p.memory)),
            Span::raw("   "),
            Span::styled("R/s ", Style::default().fg(Color::DarkGray)),
            Span::raw(human_rate(p.disk_read)),
            Span::raw("   "),
            Span::styled("W/s ", Style::default().fg(Color::DarkGray)),
            Span::raw(human_rate(p.disk_write)),
        ]),
        Line::from(highlighted_cmd_line(&cmd, &app.process_filter)),
    ];
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: false }), area);
}

fn highlighted_cmd_line<'a>(cmd: &str, filter: &str) -> Vec<Span<'a>> {
    let mut spans: Vec<Span<'a>> = vec![Span::styled(
        "CMD ".to_string(),
        Style::default().fg(Color::DarkGray),
    )];
    if filter.is_empty() {
        spans.push(Span::raw(cmd.to_string()));
        return spans;
    }
    let needle = filter.to_lowercase();
    let haystack = cmd.to_lowercase();
    let Some(start) = haystack.find(&needle) else {
        spans.push(Span::raw(cmd.to_string()));
        return spans;
    };
    let end = start + needle.len();
    if start > 0 {
        spans.push(Span::raw(cmd[..start].to_string()));
    }
    spans.push(Span::styled(
        cmd[start..end].to_string(),
        Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    ));
    if end < cmd.len() {
        spans.push(Span::raw(cmd[end..].to_string()));
    }
    spans
}

// ---------- Temps tab ----------

fn render_temps(f: &mut Frame<'_>, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(8)])
        .split(area);

    if app.temps.is_empty() {
        let msg = if app.smc.is_none() {
            format!(
                "SMC not connected: {}\n\nFan/temperature data requires the AppleSMC user-client.",
                app.smc_error.clone().unwrap_or_default()
            )
        } else {
            "No temperature SMC keys returned a value on this Mac.\n\nTry `mac_fan_mpc dump-keys` to inspect raw keys."
                .to_string()
        };
        f.render_widget(
            Paragraph::new(msg)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .title(" Temperatures "),
                )
                .wrap(Wrap { trim: true }),
            chunks[0],
        );
        return;
    }
    let mut sorted = app.temps.clone();
    sorted.sort_by(|a, b| {
        b.celsius
            .partial_cmp(&a.celsius)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let rows: Vec<Row> = sorted
        .iter()
        .map(|t| {
            Row::new(vec![
                Cell::from(t.key.clone()),
                Cell::from(t.label.clone()),
                Cell::from(format!("{:.1}", t.celsius))
                    .style(Style::default().fg(temp_color(t.celsius))),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Min(12),
            Constraint::Length(8),
        ],
    )
    .header(
        Row::new(vec!["Key", "Sensor", "°C"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(" Temperature sensors "),
    );
    f.render_widget(table, chunks[0]);

    let data: Vec<(f64, f64)> = app
        .history_temp
        .iter()
        .enumerate()
        .map(|(i, v)| (i as f64, *v as f64))
        .collect();
    let x_max = data.last().map(|(x, _)| *x).unwrap_or(1.0).max(1.0);
    let dataset = Dataset::default()
        .name("max °C")
        .marker(symbols::Marker::Braille)
        .graph_type(GraphType::Line)
        .style(Style::default().fg(app.theme.chart_temp))
        .data(&data);
    let chart = Chart::new(vec![dataset])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Hottest sensor history "),
        )
        .x_axis(Axis::default().bounds([0.0, x_max]))
        .y_axis(
            Axis::default()
                .bounds([0.0, 110.0])
                .labels(vec![Span::raw("0"), Span::raw("55"), Span::raw("110")]),
        );
    f.render_widget(chart, chunks[1]);
}

// ---------- Help overlay ----------

fn render_power(f: &mut Frame<'_>, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(6),
            Constraint::Min(8),
            Constraint::Length(6),
        ])
        .split(area);

    let p = &app.power;
    let bat = app.battery.as_ref();
    let mut lines = vec![Line::from(vec![
        Span::styled("System ", Style::default().fg(Color::DarkGray)),
        Span::raw(
            p.system_watts
                .map(|v| format!("{v:.2} W"))
                .unwrap_or_else(|| "n/a".into()),
        ),
        Span::raw("   "),
        Span::styled("CPU ", Style::default().fg(Color::DarkGray)),
        Span::raw(
            p.cpu_watts
                .map(|v| format!("{v:.2} W"))
                .unwrap_or_else(|| "n/a".into()),
        ),
        Span::raw("   "),
        Span::styled("GPU ", Style::default().fg(Color::DarkGray)),
        Span::raw(
            p.gpu_watts
                .map(|v| format!("{v:.2} W"))
                .unwrap_or_else(|| "n/a".into()),
        ),
        Span::raw("   "),
        Span::styled("Battery I ", Style::default().fg(Color::DarkGray)),
        Span::raw(
            p.battery_amperes
                .map(|v| format!("{v:.3} A"))
                .unwrap_or_else(|| "n/a".into()),
        ),
    ])];
    if let Some(b) = bat {
        let pct = b.charge_pct.map(|v| format!("{v:.0}%")).unwrap_or_default();
        let state = b.state.clone().unwrap_or_default();
        let time = b.time_remaining.clone().unwrap_or_default();
        let cycles = b.cycle_count.map(|c| format!("{c}")).unwrap_or_default();
        lines.push(Line::from(vec![
            Span::styled("Battery ", Style::default().fg(Color::DarkGray)),
            Span::raw(pct),
            Span::raw("   "),
            Span::styled("State ", Style::default().fg(Color::DarkGray)),
            Span::raw(state),
            Span::raw("   "),
            Span::styled("Remaining ", Style::default().fg(Color::DarkGray)),
            Span::raw(time),
            Span::raw("   "),
            Span::styled("Cycles ", Style::default().fg(Color::DarkGray)),
            Span::raw(cycles),
        ]));
        if let (Some(m), Some(d)) = (b.max_capacity_mah, b.design_capacity_mah) {
            let ratio = b.health_ratio.unwrap_or(0.0);
            let color = if ratio >= 0.85 {
                Color::Green
            } else if ratio >= 0.7 {
                Color::Yellow
            } else {
                Color::Red
            };
            lines.push(Line::from(vec![
                Span::styled("Health  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    format!("{:.1}%", ratio * 100.0),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("   max {m} mAh / design {d} mAh")),
            ]));
        }
    }
    lines.push(Line::from(vec![
        Span::styled("Source: ", Style::default().fg(Color::DarkGray)),
        Span::raw("PSTR (system), PCPC/PCPT/PC0C (cpu), PGPC/PGPG/PG0R (gpu), pmset (battery)"),
    ]));
    let p_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .title(" Power ");
    f.render_widget(Paragraph::new(lines).block(p_block).wrap(Wrap { trim: true }), chunks[0]);

    // History chart with multiple lines (system / cpu / gpu watts)
    let to_xy = |hist: &[f32]| -> Vec<(f64, f64)> {
        hist.iter()
            .enumerate()
            .map(|(i, v)| (i as f64, *v as f64))
            .collect()
    };
    let sys = to_xy(&app.history_power);
    let cpu_w = to_xy(&app.history_cpu_watts);
    let gpu_w = to_xy(&app.history_gpu_watts);
    let max_w = app
        .history_power
        .iter()
        .chain(app.history_cpu_watts.iter())
        .chain(app.history_gpu_watts.iter())
        .copied()
        .fold(10.0f32, f32::max)
        .max(10.0) as f64;
    let x_max = sys.last().map(|(x, _)| *x).unwrap_or(1.0).max(1.0);
    let mut datasets = vec![
        Dataset::default()
            .name("system W")
            .marker(symbols::Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(app.theme.chart_power))
            .data(&sys),
    ];
    let cpu_has_signal = app.history_cpu_watts.iter().any(|v| *v > 0.0);
    let gpu_has_signal = app.history_gpu_watts.iter().any(|v| *v > 0.0);
    if cpu_has_signal {
        datasets.push(
            Dataset::default()
                .name("cpu W")
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::default().fg(app.theme.chart_cpu))
                .data(&cpu_w),
        );
    }
    if gpu_has_signal {
        datasets.push(
            Dataset::default()
                .name("gpu W")
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::default().fg(app.theme.chart_gpu))
                .data(&gpu_w),
        );
    }
    let chart = Chart::new(datasets)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Power history "),
        )
        .x_axis(Axis::default().bounds([0.0, x_max]))
        .y_axis(
            Axis::default()
                .bounds([0.0, max_w * 1.1])
                .labels(vec![
                    Span::raw("0"),
                    Span::raw(format!("{:.0}", max_w / 2.0)),
                    Span::raw(format!("{:.0}W", max_w)),
                ]),
        )
        .legend_position(Some(LegendPosition::TopRight));
    f.render_widget(chart, chunks[1]);

    // GPU memory sparkline (bottom row)
    let gpu_mem_max = app
        .history_gpu_mem
        .iter()
        .copied()
        .fold(1.0f32, f32::max);
    let peak_gib = app.gpu_mem_peak as f32 / 1_073_741_824.0;
    let gpu_mem_label = format!(
        " GPU memory (in-use) — current {:.2} GiB · window-max {:.2} GiB · session-peak {:.2} GiB ",
        app.history_gpu_mem.last().copied().unwrap_or(0.0),
        gpu_mem_max,
        peak_gib,
    );
    let spark = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(gpu_mem_label),
        )
        .data(hist_u64(
            &app.history_gpu_mem
                .iter()
                .map(|v| v / gpu_mem_max.max(0.001) * 100.0)
                .collect::<Vec<_>>(),
            100.0,
        ))
        .max(100)
        .style(Style::default().fg(app.theme.chart_fan));
    f.render_widget(spark, chunks[2]);
}

fn render_action_confirm(f: &mut Frame<'_>, area: Rect, action: crate::app::PendingAction) {
    let signal = action.kind.label();
    let destructive = action.kind.destructive();
    let w = 64.min(area.width.saturating_sub(4));
    let h = 7.min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect::new(x, y, w, h);
    f.render_widget(Clear, modal);
    let lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::raw("  Send "),
            Span::styled(
                signal.to_string(),
                Style::default()
                    .fg(if destructive { Color::Red } else { Color::Yellow })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" to "),
            Span::styled(action.name.clone(), Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(format!(" (PID {})?", action.pid)),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("y / Enter", Style::default().fg(Color::Green).bold()),
            Span::raw(" confirm   "),
            Span::styled("n / Esc / any other", Style::default().fg(Color::DarkGray).bold()),
            Span::raw(" cancel"),
        ]),
    ];
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .title(" Confirm ")
        .border_style(Style::default().fg(if destructive { Color::Red } else { Color::Yellow }));
    f.render_widget(Paragraph::new(lines).block(block), modal);
}

fn render_network_overlay(f: &mut Frame<'_>, area: Rect, n: crate::app::NetworkOverlay) {
    let w = (area.width as i32 - 6).max(40) as u16;
    let h = (area.height as i32 - 4).max(10) as u16;
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect::new(x, y, w, h);
    f.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Cyan))
        .title(" Network connections (lsof -iTCP -iUDP)  Esc / N / q to close ");
    let inner = block.inner(modal);
    f.render_widget(block, modal);
    if let Some(err) = &n.error {
        f.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    "could not collect lsof output:",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                )),
                Line::from(err.clone()),
            ]),
            inner,
        );
        return;
    }
    let total = n.lines.len();
    let scroll = n.scroll.min(total.saturating_sub(1).max(0));
    let height = inner.height as usize;
    let visible = height.min(total.saturating_sub(scroll));
    let lines: Vec<Line> = n
        .lines
        .iter()
        .skip(scroll)
        .take(visible)
        .enumerate()
        .map(|(i, l)| {
            // First row is the lsof header (COMMAND PID USER …).
            if scroll == 0 && i == 0 {
                Line::from(Span::styled(
                    l.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(l.clone())
            }
        })
        .collect();
    let title = format!(
        "{}/{} — ↑↓ scroll, PgUp/PgDn ±10, Home top",
        scroll + 1,
        total
    );
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::TOP)
                .border_style(Style::default().fg(Color::DarkGray))
                .title(title),
        ),
        inner,
    );
}

fn render_fan_target_input(f: &mut Frame<'_>, area: Rect, state: crate::app::FanTargetState) {
    let w = 62.min(area.width.saturating_sub(4));
    let h = 7.min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect::new(x, y, w, h);
    f.render_widget(Clear, modal);
    let lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::raw(format!(
                "  Set fan F{} target RPM (range {:.0} – {:.0}): ",
                state.fan_index, state.min, state.max
            )),
            Span::styled(
                format!("{}_", state.buf),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("Enter", Style::default().fg(Color::Green).bold()),
            Span::raw(" apply  ·  "),
            Span::styled("Esc", Style::default().fg(Color::DarkGray).bold()),
            Span::raw(" cancel  ·  switches fan into forced mode (root required)"),
        ]),
    ];
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .title(" set target RPM ")
        .border_style(Style::default().fg(Color::Cyan));
    f.render_widget(Paragraph::new(lines).block(block), modal);
}

fn render_process_detail_overlay(f: &mut Frame<'_>, area: Rect, d: crate::app::ProcessDetail) {
    let w = (area.width as i32 - 6).max(40) as u16;
    let h = (area.height as i32 - 4).max(10) as u16;
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect::new(x, y, w, h);
    f.render_widget(Clear, modal);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(Color::Cyan))
        .title(format!(" {} (PID {})  Esc / i / q to close ", d.name, d.pid));
    let inner = block.inner(modal);
    f.render_widget(block, modal);

    // Top: summary, bottom: lsof output.
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Min(1)])
        .split(inner);

    let summary_lines: Vec<Line> = d
        .summary
        .iter()
        .map(|s| Line::from(s.clone()))
        .collect();
    f.render_widget(Paragraph::new(summary_lines).wrap(Wrap { trim: false }), chunks[0]);

    let lsof_height = chunks[1].height as usize;
    if let Some(err) = &d.error {
        f.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    "could not collect lsof output:",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                )),
                Line::from(err.clone()),
            ])
            .wrap(Wrap { trim: false }),
            chunks[1],
        );
        return;
    }
    // Apply search filter case-insensitively. The lsof header row is always
    // retained so the user keeps their column reference.
    let needle = d.search.to_lowercase();
    let header_keep = d.lsof_lines.first().cloned();
    let filtered: Vec<(usize, &String)> = if needle.is_empty() {
        d.lsof_lines.iter().enumerate().collect()
    } else {
        d.lsof_lines
            .iter()
            .enumerate()
            .filter(|(i, l)| *i == 0 || l.to_lowercase().contains(&needle))
            .collect()
    };
    let total = filtered.len();
    let scroll = d.scroll.min(total.saturating_sub(1).max(0));
    let visible = lsof_height.min(total.saturating_sub(scroll));
    let lines: Vec<Line> = filtered
        .iter()
        .skip(scroll)
        .take(visible)
        .map(|(idx, l)| {
            if *idx == 0 && header_keep.is_some() {
                Line::from(Span::styled(
                    (*l).clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from((*l).clone())
            }
        })
        .collect();
    let search_suffix = if d.search_input {
        format!(" — /{}_", d.search)
    } else if !d.search.is_empty() {
        format!(" — /{} ({} match)", d.search, total.saturating_sub(1))
    } else {
        " — / to search".to_string()
    };
    let title = format!(
        "lsof (lines {}-{} / {}) — ↑↓ scroll, PgUp/PgDn ±10, Home top{}",
        scroll + 1,
        scroll + visible,
        total,
        search_suffix,
    );
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::TOP)
                .title(title)
                .border_style(Style::default().fg(Color::DarkGray)),
        ),
        chunks[1],
    );
}

fn render_renice_input(f: &mut Frame<'_>, area: Rect, state: crate::app::ReniceState) {
    let w = 60.min(area.width.saturating_sub(4));
    let h = 7.min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect::new(x, y, w, h);
    f.render_widget(Clear, modal);
    let lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::raw("  Renice "),
            Span::styled(
                state.name.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(" (PID {}) to: ", state.pid)),
            Span::styled(
                format!("{}_", state.buf),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw("  range -20..=20  ·  "),
            Span::styled("Enter", Style::default().fg(Color::Green).bold()),
            Span::raw(" confirm  ·  "),
            Span::styled("Esc", Style::default().fg(Color::DarkGray).bold()),
            Span::raw(" cancel  ·  lower nice = higher priority (root)"),
        ]),
    ];
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .title(" renice ")
        .border_style(Style::default().fg(Color::Cyan));
    f.render_widget(Paragraph::new(lines).block(block), modal);
}

fn render_help(f: &mut Frame<'_>, area: Rect) {
    let w = 70.min(area.width.saturating_sub(4));
    let h = 22.min(area.height.saturating_sub(4));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    let modal = Rect::new(x, y, w, h);
    f.render_widget(Clear, modal);
    let lines = vec![
        Line::from(vec![Span::styled(
            "Keyboard shortcuts",
            Style::default().add_modifier(Modifier::BOLD),
        )])
        .alignment(Alignment::Center),
        Line::from(""),
        Line::from(" q / Ctrl-C     quit"),
        Line::from(" Tab / Shift-Tab next / previous tab"),
        Line::from(" 1..7           jump to tab"),
        Line::from(" p              pause / resume polling"),
        Line::from(" r              force refresh"),
        Line::from(" e              export snapshot to ~/.config/mac_fan_mpc/snapshots/"),
        Line::from(" ? / F1         this help"),
        Line::from(""),
        Line::from(vec![Span::styled(
            "Processes tab",
            Style::default().add_modifier(Modifier::BOLD),
        )]),
        Line::from(" ↑ / ↓          move selection"),
        Line::from(" PgUp / PgDn    move by 10"),
        Line::from(" s              cycle sort column"),
        Line::from(" t              toggle tree / flat view"),
        Line::from(" /              filter by name/cmd/pid"),
        Line::from(" k / K          SIGTERM / SIGKILL selected"),
        Line::from(" z / c          SIGSTOP (pause) / SIGCONT (resume)"),
        Line::from(" n              renice (-20..=20, lower nice → higher priority)"),
        Line::from(" i              info overlay (lsof output, scrollable, Esc closes)"),
        Line::from(" Space          pin / unpin selected (stays at top, ★ marker)"),
        Line::from(" E              export current process list to CSV"),
        Line::from(""),
        Line::from(vec![Span::styled(
            "Power tab",
            Style::default().add_modifier(Modifier::BOLD),
        )]),
        Line::from(" R              reset GPU-memory session peak"),
        Line::from(""),
        Line::from(vec![Span::styled(
            "Disk/Net tab",
            Style::default().add_modifier(Modifier::BOLD),
        )]),
        Line::from(" N              open network-connections overlay (lsof -i, scrollable)"),
        Line::from(""),
        Line::from(vec![Span::styled(
            "Fans tab (root required for writes)",
            Style::default().add_modifier(Modifier::BOLD),
        )]),
        Line::from(" ↑ / ↓          select fan"),
        Line::from(" a / f          mode auto / forced"),
        Line::from(" + / -          target ± 100 rpm   ([ / ] = ± 500)"),
        Line::from(" m / n          target = max / min"),
        Line::from(" s              prompt for exact target RPM"),
        Line::from(" C              capture current (hot temp, fan rpm) into 'live' preset"),
    ];
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Double)
        .title(" Help ")
        .border_style(Style::default().fg(Color::Cyan));
    let p = Paragraph::new(lines).block(block).wrap(Wrap { trim: false });
    f.render_widget(p, modal);
}

// ---------- helpers ----------

fn highlighted_name_cell<'a>(name: &str, filter: &str) -> Cell<'a> {
    if filter.is_empty() {
        return Cell::from(name.to_string());
    }
    let needle = filter.to_lowercase();
    let haystack = name.to_lowercase();
    let Some(start) = haystack.find(&needle) else {
        return Cell::from(name.to_string());
    };
    let end = start + needle.len();
    let mut spans: Vec<Span> = Vec::new();
    if start > 0 {
        spans.push(Span::raw(name[..start].to_string()));
    }
    spans.push(Span::styled(
        name[start..end].to_string(),
        Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    ));
    if end < name.len() {
        spans.push(Span::raw(name[end..].to_string()));
    }
    Cell::from(Line::from(spans))
}

fn format_power(p: &crate::smc::PowerInfo) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(s) = p.system_watts {
        parts.push(format!("sys {s:.1}W"));
    }
    if let Some(c) = p.cpu_watts {
        parts.push(format!("cpu {c:.1}W"));
    }
    if let Some(g) = p.gpu_watts {
        parts.push(format!("gpu {g:.1}W"));
    }
    if parts.is_empty() {
        "n/a".into()
    } else {
        parts.join(" / ")
    }
}

fn hist_u64(values: &[f32], max: f32) -> Vec<u64> {
    values
        .iter()
        .map(|v| (v.clamp(0.0, max)) as u64)
        .collect()
}
