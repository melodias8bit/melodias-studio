use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Gauge, List, ListItem, Padding, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use crate::config::Config;
use crate::pipeline::{self, Msg, STAGES, Selection, State};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Url,
    Vibe,
    Cast,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReviewField {
    Images,
    Audio,
}

struct Review {
    images: Vec<pipeline::Candidate>,
    audios: Vec<pipeline::Candidate>,
    image: usize,
    audio: usize,
    field: ReviewField,
    note: Option<String>,
}

struct App {
    cfg: Config,
    url: String,
    vibe: String,
    field: Field,
    cast: usize,
    states: Vec<State>,
    logs: Vec<String>,
    rx: Option<Receiver<Msg>>,
    running: bool,
    summary: Option<String>,
    tick: u64,
    log: Option<File>,
    decisions: Option<Sender<Selection>>,
    review: Option<Review>,
    splash_until: Instant,
    no_reference: bool,
    resume: bool,
}

impl App {
    fn new(cfg: Config) -> Self {
        Self {
            cfg,
            url: String::new(),
            vibe: String::new(),
            field: Field::Url,
            cast: 0,
            states: vec![State::Pending; STAGES.len()],
            logs: Vec::new(),
            rx: None,
            running: false,
            summary: None,
            tick: 0,
            log: None,
            decisions: None,
            review: None,
            splash_until: Instant::now() + Duration::from_millis(1500),
            no_reference: false,
            resume: false,
        }
    }

    fn start(&mut self) {
        if self.running {
            return;
        }
        let spec = match run_spec(&self.url, &self.vibe, self.no_reference, self.resume) {
            Ok(spec) => spec,
            Err(error) => {
                self.summary = Some(format!("failed: {error}"));
                return;
            }
        };
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.states = vec![State::Pending; STAGES.len()];
        self.logs.clear();
        self.summary = None;
        self.review = None;
        self.running = true;
        self.open_log();
        let mut cfg = self.cfg.clone();
        cfg.image_composition = self.cast_value();
        let decisions = pipeline::spawn(cfg, spec, tx);
        self.decisions = Some(decisions);
    }

    /// Short labels for the cast selector. Index 0 is Auto (whatever
    /// `IMAGE_COMPOSITION` resolved to); the rest map 1:1 to
    /// `prompts/image_composition.toml`.
    fn cast_label(&self) -> &'static str {
        match self.cast {
            1 => "Solo",
            2 => "Duo",
            3 => "Group",
            4 => "Landscape",
            _ => "Auto",
        }
    }

    /// The `IMAGE_COMPOSITION` value this run will use.
    fn cast_value(&self) -> String {
        if self.cast == 0 {
            return self.cfg.image_composition.clone();
        }
        crate::prompts::image_compositions()
            .get(self.cast - 1)
            .unwrap_or(&"auto")
            .to_string()
    }

    fn cycle_cast(&mut self, delta: isize) {
        const OPTIONS: usize = 5;
        let next = (self.cast as isize + delta).rem_euclid(OPTIONS as isize);
        self.cast = next as usize;
        self.summary = None;
    }

    fn splash_active(&self) -> bool {
        Instant::now() < self.splash_until
    }

    fn review_key(&mut self, code: KeyCode) {
        let mut confirm = None;
        if let Some(review) = self.review.as_mut() {
            match code {
                KeyCode::Tab => {
                    review.field = match review.field {
                        ReviewField::Images => ReviewField::Audio,
                        ReviewField::Audio => ReviewField::Images,
                    };
                }
                KeyCode::Char(digit @ '1'..='9') => {
                    let index = (digit as u8 - b'1') as usize;
                    match review.field {
                        ReviewField::Images => {
                            if index < review.images.len() {
                                review.image = index;
                            }
                        }
                        ReviewField::Audio => {
                            if index < review.audios.len() {
                                review.audio = index;
                            }
                        }
                    }
                }
                KeyCode::Enter => {
                    confirm = Some(Selection {
                        image: review.image,
                        audio: review.audio,
                    });
                }
                _ => {}
            }
        }
        if let Some(selection) = confirm {
            if let Some(tx) = self.decisions.as_ref() {
                let _ = tx.send(selection);
            }
            write_line(
                &mut self.log,
                &format!(
                    "selected image {} and audio draft {}",
                    selection.image + 1,
                    selection.audio + 1
                ),
            );
            self.review = None;
        }
    }

    fn open_log(&mut self) {
        let path = self.cfg.out_dir.join(format!("run-{}.log", unix_seconds()));
        if let Some(parent) = path.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            self.log = None;
            return;
        }
        match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(file) => {
                crate::media::set_child_log(path.clone());
                self.log = Some(file);
                let label = format!("log: {}", path.display());
                write_line(
                    &mut self.log,
                    &format!("♪ melodias-studio · {}", self.cfg.ssh_host),
                );
                write_line(&mut self.log, &label);
                self.logs.push(label);
            }
            Err(_) => self.log = None,
        }
    }

    fn drain(&mut self) {
        let Some(rx) = &self.rx else { return };
        loop {
            match rx.try_recv() {
                Ok(Msg::Stage(idx, state)) => {
                    if let Some(label) = pipeline::stage_label(idx, state) {
                        write_line(&mut self.log, &label);
                    }
                    if let Some(slot) = self.states.get_mut(idx) {
                        *slot = state;
                    }
                }
                Ok(Msg::Log(text)) => {
                    write_line(&mut self.log, &format!("   · {text}"));
                    self.logs.push(text);
                }
                Ok(Msg::Choose(request)) => {
                    write_line(
                        &mut self.log,
                        "review: choose one image and one audio draft",
                    );
                    let selection = request.suggestion.unwrap_or(request.default);
                    self.review = Some(Review {
                        images: request.pool.images,
                        audios: request.pool.audios,
                        image: selection.image,
                        audio: selection.audio,
                        field: ReviewField::Images,
                        note: request.note,
                    });
                }
                Ok(Msg::Done(result)) => {
                    self.running = false;
                    match result {
                        Ok(outcome) => {
                            write_line(&mut self.log, "");
                            write_line(
                                &mut self.log,
                                &format!(
                                    "✔ done · seed {} · {}",
                                    outcome.seed,
                                    outcome.audio.display()
                                ),
                            );
                            write_line(
                                &mut self.log,
                                &format!("✔ thumbnail · {}", outcome.image.display()),
                            );
                            self.summary = Some(format!(
                                "done · seed {} · {}",
                                outcome.seed,
                                outcome.audio.display()
                            ));
                            self.logs
                                .push(format!("thumbnail: {}", outcome.image.display()));
                            write_line(
                                &mut self.log,
                                &format!("✔ video · {}", outcome.video.display()),
                            );
                            self.logs
                                .push(format!("video: {}", outcome.video.display()));
                            self.logs.push(format!("prompt: {}", outcome.image_prompt));
                        }
                        Err(err) => {
                            write_line(&mut self.log, &format!("✖ failed: {err}"));
                            self.summary = Some(format!("failed: {err}"));
                        }
                    }
                    self.log = None;
                    self.decisions = None;
                    self.review = None;
                    self.rx = None;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.running = false;
                    self.rx = None;
                    break;
                }
            }
        }
    }
}

/// The TUI equivalent of the headless parser: an empty URL is allowed, and
/// `no_reference` mirrors `--no-reference` so `AUDIO_REFERENCE` cannot silently
/// turn an empty URL back into a referenced run. `resume` mirrors `--resume`.
/// The TUI always runs the full pipeline; `--audio-only` stays headless-only.
fn run_spec(
    url: &str,
    vibe: &str,
    no_reference: bool,
    resume: bool,
) -> Result<pipeline::RunSpec, String> {
    let vibe = vibe.trim();
    if vibe.is_empty() {
        return Err("the vibe cannot be empty".to_string());
    }
    let url = url.trim();
    if no_reference && !url.is_empty() {
        return Err("remove the reference URL or turn off vibe-only".to_string());
    }
    Ok(pipeline::RunSpec {
        url: if no_reference || url.is_empty() {
            None
        } else {
            Some(url.to_string())
        },
        vibe: vibe.to_string(),
        reference: !no_reference,
        resume,
        audio_only: false,
    })
}

pub fn run(terminal: &mut DefaultTerminal, cfg: Config) -> std::io::Result<()> {
    let mut app = App::new(cfg);
    loop {
        terminal.draw(|frame| draw(frame, &app))?;
        app.drain();
        app.tick = app.tick.wrapping_add(1);
        if event::poll(Duration::from_millis(100))?
            && let Event::Key(key) = event::read()?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if app.review.is_some() {
                app.review_key(key.code);
                continue;
            }
            app.splash_until = Instant::now();
            match key.code {
                // `q` used to quit here, but it also fires while typing: pasting
                // a URL containing `q` (like `watch?v=dqWJ...`) closed the TUI.
                // Quit on Esc or Ctrl+C instead, which never collide with input.
                KeyCode::Esc if !app.running => return Ok(()),
                KeyCode::Char('c')
                    if key.modifiers.contains(KeyModifiers::CONTROL) && !app.running =>
                {
                    return Ok(());
                }
                KeyCode::Char('r')
                    if key.modifiers.contains(KeyModifiers::CONTROL) && !app.running =>
                {
                    app.no_reference = !app.no_reference;
                    app.summary = None;
                }
                KeyCode::Char('u')
                    if key.modifiers.contains(KeyModifiers::CONTROL) && !app.running =>
                {
                    app.resume = !app.resume;
                    app.summary = None;
                }
                KeyCode::Tab => {
                    app.field = match app.field {
                        Field::Url => Field::Vibe,
                        Field::Vibe => Field::Cast,
                        Field::Cast => Field::Url,
                    }
                }
                KeyCode::Left if app.field == Field::Cast && !app.running => {
                    app.cycle_cast(-1);
                }
                KeyCode::Right if app.field == Field::Cast && !app.running => {
                    app.cycle_cast(1);
                }
                KeyCode::Enter => match app.field {
                    Field::Url => app.field = Field::Vibe,
                    Field::Vibe => app.field = Field::Cast,
                    Field::Cast => app.start(),
                },
                KeyCode::Backspace => match app.field {
                    Field::Url => {
                        app.url.pop();
                    }
                    Field::Vibe => {
                        app.vibe.pop();
                    }
                    Field::Cast => {}
                },
                KeyCode::Char(digit @ '1'..='5') if app.field == Field::Cast && !app.running => {
                    app.cast = (digit as u8 - b'1') as usize;
                    app.summary = None;
                }
                KeyCode::Char(c) if !app.running => match app.field {
                    Field::Url => app.url.push(c),
                    Field::Vibe => app.vibe.push(c),
                    Field::Cast => {}
                },
                _ => {}
            }
        }
    }
}

fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if app.splash_active() {
        crate::banner::draw(frame, area, &app.cfg.gpu_label);
        return;
    }
    if app.review.is_some() {
        draw_review(frame, app, area);
        return;
    }
    let gauge_height = if area.height < 30 { 1 } else { 3 };
    let [header_area, inputs_area, gauge_area, body_area, status_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(4),
        Constraint::Length(gauge_height),
        Constraint::Min(8),
        Constraint::Length(1),
    ])
    .spacing(1)
    .areas(area);

    let [url_area, vibe_area, cast_area] = Layout::horizontal([
        Constraint::Percentage(48),
        Constraint::Percentage(32),
        Constraint::Percentage(20),
    ])
    .spacing(1)
    .areas(inputs_area);

    draw_header(frame, app, header_area);
    let url_title = if app.no_reference {
        "Reference URL (vibe-only)"
    } else {
        "Reference URL (optional)"
    };
    draw_input(frame, app, url_area, Field::Url, url_title);
    draw_input(frame, app, vibe_area, Field::Vibe, "Vibe or concept");
    draw_input(frame, app, cast_area, Field::Cast, "Cast");
    draw_gauge(frame, app, gauge_area);
    draw_body(frame, app, body_area);
    draw_status(frame, app, status_area);
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let line = Line::from(vec![
        Span::styled(
            " ♪ ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "melodias-studio",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("   {} · {}", app.cfg.ssh_host, app.cfg.gpu_label),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_input(frame: &mut Frame, app: &App, area: Rect, field: Field, title: &str) {
    let active = app.field == field && !app.running;
    let color = if active { Color::Cyan } else { Color::DarkGray };
    let marker = if active { "▶ " } else { "  " };
    let block = Block::default()
        .borders(Borders::ALL)
        .padding(Padding::horizontal(1))
        .border_style(Style::default().fg(color))
        .title(Span::styled(
            format!("{marker}{title}"),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
    let text = match field {
        Field::Url => app.url.clone(),
        Field::Vibe => app.vibe.clone(),
        Field::Cast => {
            if active {
                format!("< {} >", app.cast_label())
            } else {
                app.cast_label().to_string()
            }
        }
    };
    let mut spans = vec![Span::raw(text)];
    if active && field != Field::Cast {
        let cursor = if app.tick % 4 < 2 { "▏" } else { " " };
        spans.push(Span::styled(cursor, Style::default().fg(Color::Cyan)));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans))
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_gauge(frame: &mut Frame, app: &App, area: Rect) {
    let total = STAGES.len();
    let ok = app
        .states
        .iter()
        .filter(|state| matches!(state, State::Ok | State::Skipped))
        .count();
    let failed = app.states.contains(&State::Failed);
    let current = app
        .states
        .iter()
        .position(|state| *state == State::Running)
        .and_then(|idx| STAGES.get(idx).copied());
    let color = if failed {
        Color::Red
    } else if ok == total {
        Color::Green
    } else if current.is_some() {
        Color::Yellow
    } else {
        Color::Cyan
    };
    let percent = ok * 100 / total;
    let label = match current {
        Some(name) => format!("{ok}/{total} · {percent}% · {name}"),
        None if ok == total => format!("{ok}/{total} · complete"),
        None => format!("{ok}/{total} · {percent}%"),
    };
    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(color))
        .ratio(ok as f64 / total as f64)
        .label(label);
    if area.height >= 3 {
        frame.render_widget(
            gauge.block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Progress ")
                    .border_style(Style::default().fg(Color::DarkGray)),
            ),
            area,
        );
    } else {
        frame.render_widget(gauge, area);
    }
}

fn draw_review(frame: &mut Frame, app: &App, area: Rect) {
    let Some(review) = &app.review else {
        return;
    };
    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled("Choose ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            "one image",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" and ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            "one audio draft",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    if let Some(note) = &review.note {
        lines.push(Line::from(Span::styled(
            format!("Judge: {note}"),
            Style::default().fg(Color::Yellow),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        if review.field == ReviewField::Images {
            "▶ Images"
        } else {
            "  Images"
        },
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for (index, candidate) in review.images.iter().enumerate() {
        lines.push(candidate_line(index, candidate, review.image));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        if review.field == ReviewField::Audio {
            "▶ Audio drafts"
        } else {
            "  Audio drafts"
        },
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for (index, candidate) in review.audios.iter().enumerate() {
        lines.push(candidate_line(index, candidate, review.audio));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Open the files under candidates/ to inspect them.",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(Span::styled(
        "Tab switch · 1-9 select · Enter confirm",
        Style::default().fg(Color::DarkGray),
    )));
    frame.render_widget(
        Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Review ")
                    .border_style(Style::default().fg(Color::Cyan)),
            )
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn candidate_line(index: usize, candidate: &pipeline::Candidate, selected: usize) -> Line<'static> {
    let mark = if index == selected { "●" } else { "○" };
    let name = candidate
        .file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let style = if index == selected {
        Style::default()
            .fg(Color::Green)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    Line::from(Span::styled(
        format!("  {mark} {}. {name}  (seed {})", index + 1, candidate.seed),
        style,
    ))
}

fn draw_body(frame: &mut Frame, app: &App, area: Rect) {
    let [stages_area, log_area] = Layout::horizontal([Constraint::Length(28), Constraint::Min(20)])
        .spacing(1)
        .areas(area);
    draw_stages(frame, app, stages_area);
    draw_log(frame, app, log_area);
}

fn draw_stages(frame: &mut Frame, app: &App, area: Rect) {
    let spinner = ["◐", "◓", "◑", "◒"][(app.tick / 2 % 4) as usize];
    let ok = app
        .states
        .iter()
        .filter(|state| matches!(state, State::Ok | State::Skipped))
        .count();
    let items: Vec<ListItem> = STAGES
        .iter()
        .zip(&app.states)
        .enumerate()
        .map(|(idx, (name, state))| {
            let (mark, color, bold) = match state {
                State::Pending => ("○", Color::DarkGray, false),
                State::Running => (spinner, Color::Yellow, true),
                State::Ok => ("✔", Color::Green, false),
                State::Skipped => ("-", Color::DarkGray, false),
                State::Failed => ("✖", Color::Red, true),
            };
            let mut style = Style::default().fg(color);
            if bold {
                style = style.add_modifier(Modifier::BOLD);
            }
            ListItem::new(Line::from(vec![
                Span::styled(format!("{mark} "), style),
                Span::styled(
                    format!("{:02} ", idx + 1),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(*name, style),
            ]))
        })
        .collect();
    frame.render_widget(
        List::new(items).block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" Stages · {ok}/{} ", STAGES.len()))
                .border_style(Style::default().fg(Color::DarkGray)),
        ),
        area,
    );
}

fn draw_log(frame: &mut Frame, app: &App, area: Rect) {
    let height = area.height.saturating_sub(2) as usize;
    let width = area.width.saturating_sub(2) as usize;
    let mut expanded: Vec<Line> = Vec::new();
    if app.logs.is_empty() {
        expanded.push(Line::from(Span::styled(
            "No activity yet. Enter starts the run.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for text in &app.logs {
            let parts: Vec<&str> = text.split('\n').collect();
            for (i, part) in parts.iter().enumerate() {
                if i == 0 && is_stage_line(part) && !expanded.is_empty() {
                    expanded.push(separator_line(width));
                }
                expanded.push(log_line(part));
            }
        }
    }
    let start = expanded.len().saturating_sub(height);
    let lines = if expanded.is_empty() {
        vec![]
    } else {
        expanded[start..].to_vec()
    };
    frame.render_widget(
        Paragraph::new(lines)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Log ")
                    .border_style(Style::default().fg(Color::DarkGray)),
            )
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn is_stage_line(text: &str) -> bool {
    text.starts_with("▶ ") || text.starts_with("✔ ") || text.starts_with("✖ ")
}

fn separator_line(width: usize) -> Line<'static> {
    let rule: String = "─".repeat(width.max(8));
    Line::from(Span::styled(rule, Style::default().fg(Color::DarkGray)))
}

fn log_line(text: &str) -> Line<'static> {
    if text.is_empty() {
        return Line::from("");
    }
    // Stage transitions get full-line treatment with a separator above.
    if let Some(rest) = text.strip_prefix("▶ ") {
        return Line::from(vec![
            Span::styled(
                "▶ ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                rest.to_string(),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
    }
    if let Some(rest) = text.strip_prefix("✔ ") {
        return Line::from(vec![
            Span::styled(
                "✔ ",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                rest.to_string(),
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
    }
    if let Some(rest) = text.strip_prefix("✖ ") {
        return Line::from(vec![
            Span::styled(
                "✖ ",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                rest.to_string(),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
        ]);
    }
    if text.starts_with("- ") && text.contains("(skipped)") {
        return Line::from(Span::styled(
            text.to_string(),
            Style::default().fg(Color::DarkGray),
        ));
    }
    if let Some(rest) = text.strip_prefix("attempt ")
        && let Some((num, _)) = rest.split_once(':')
        && num.trim().parse::<u32>().is_ok()
    {
        let (head, tail) = text.split_at(text.find(':').unwrap_or(text.len()));
        let tail_lower = tail.to_lowercase();
        let tail_style = if tail_lower.contains("failed") || tail_lower.contains("error") {
            Style::default().fg(Color::Red)
        } else {
            Style::default()
        };
        return Line::from(vec![
            Span::styled(
                head.to_string(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(tail.to_string(), tail_style),
        ]);
    }
    let lower = text.to_lowercase();
    if lower.contains("failed") {
        return Line::from(Span::styled(
            text.to_string(),
            Style::default().fg(Color::Red),
        ));
    }
    if lower.starts_with("warning") {
        return match text.split_once(':') {
            Some((head, tail)) => Line::from(vec![
                Span::styled(
                    format!("{head}:"),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(tail.to_string(), Style::default().fg(Color::Yellow)),
            ]),
            None => Line::from(Span::styled(
                text.to_string(),
                Style::default().fg(Color::Yellow),
            )),
        };
    }
    // Finding codes: [CODE bar N] message.
    if let Some(tag_end) = text.strip_prefix('[').and_then(|_| text.find(']')) {
        let (tag, rest) = text.split_at(tag_end + 1);
        return Line::from(vec![
            Span::styled(
                tag.to_string(),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(rest.to_string(), Style::default()),
        ]);
    }
    // Success artifact lines stay green, like before.
    if lower.starts_with("thumbnail:") || lower.starts_with("video:") {
        return Line::from(Span::styled(
            text.to_string(),
            Style::default().fg(Color::Green),
        ));
    }
    // Generic "key: value" lines get a highlighted key.
    if let Some(colon) = text.find(": ") {
        let (head, _) = text.split_at(colon);
        if !head.is_empty() && head.len() <= 24 && !head.contains("  ") {
            let (head, tail) = text.split_at(colon);
            return Line::from(vec![
                Span::styled(
                    head.to_string(),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(tail.to_string(), Style::default()),
            ]);
        }
    }
    Line::from(Span::styled(text.to_string(), Style::default()))
}

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    let line = if let Some(summary) = &app.summary {
        let color = if summary.starts_with("failed") {
            Color::Red
        } else {
            Color::Green
        };
        Line::from(vec![
            Span::styled(" ● ", Style::default().fg(color)),
            Span::styled(
                summary.as_str(),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
        ])
    } else if app.running {
        Line::from(vec![
            Span::styled(" ◐ ", Style::default().fg(Color::Yellow)),
            Span::styled(
                "running",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " · the current stage is highlighted above",
                Style::default().fg(Color::DarkGray),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled(" Tab", key_style()),
            Span::styled(" field  ", hint_style()),
            Span::styled(" ←/→", key_style()),
            Span::styled(" cast  ", hint_style()),
            Span::styled(" Enter", key_style()),
            Span::styled(" next / run  ", hint_style()),
            Span::styled(" Ctrl+R", key_style()),
            Span::styled(" vibe-only  ", hint_style()),
            Span::styled(" Ctrl+U", key_style()),
            Span::styled(
                if app.resume {
                    " resume on  "
                } else {
                    " resume  "
                },
                hint_style(),
            ),
            Span::styled(" Esc", key_style()),
            Span::styled(" quit", hint_style()),
        ])
    };
    frame.render_widget(Paragraph::new(line), area);
}

fn key_style() -> Style {
    Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD)
}

fn hint_style() -> Style {
    Style::default().fg(Color::DarkGray)
}

fn write_line(log: &mut Option<File>, line: &str) {
    if let Some(file) = log.as_mut() {
        let _ = writeln!(file, "{line}");
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "tests/app.rs"]
mod tests;
