use std::env;
use std::io::{self, IsTerminal, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Format a duration cleanly for terminal output (e.g. `394ms`, `31.4s`).
pub fn fmt_duration(d: Duration) -> String {
    let secs = d.as_secs_f64();
    if secs < 1.0 {
        format!("{}ms", d.as_millis())
    } else {
        format!("{secs:.1}s")
    }
}

struct BoardState {
    tags: Vec<&'static str>,
    lines: Vec<String>,
    tag_width: usize,
}

/// Thread-safe multi-line terminal progress board.
///
/// Each phase owns a dedicated row. On interactive terminals (Windows Terminal /
/// Win10+ conhost, macOS Terminal/iTerm2, Linux xterm), rows are updated in place
/// using standard ANSI cursor movement (`CSI n A` / `CSI 2 K` / `CSI n B`).
/// When stdout is redirected (pipes, files, CI), no ANSI escapes are emitted and
/// only final phase summaries and warnings are printed cleanly line by line.
pub struct ProgressBoard {
    is_tty: bool,
    state: Mutex<BoardState>,
}

impl ProgressBoard {
    pub fn new(rows: &[(&'static str, &str)]) -> Arc<Self> {
        let is_tty = io::stdout().is_terminal()
            && env::var_os("TERM")
                .map(|t| t != "dumb")
                .unwrap_or(true);

        let tag_width = rows.iter().map(|(t, _)| t.len()).max().unwrap_or(0);
        let tags: Vec<&'static str> = rows.iter().map(|(t, _)| *t).collect();
        let lines: Vec<String> = rows.iter().map(|(_, init)| (*init).to_string()).collect();

        if is_tty {
            let mut out = io::stdout().lock();
            for (tag, line) in tags.iter().zip(lines.iter()) {
                let _ = writeln!(out, "{}", format_row(tag, tag_width, line));
            }
            let _ = out.flush();
        }

        Arc::new(Self {
            is_tty,
            state: Mutex::new(BoardState {
                tags,
                lines,
                tag_width,
            }),
        })
    }

    pub fn is_tty(&self) -> bool {
        self.is_tty
    }

    /// Update a phase's live status line (in-place on TTY; silent on non-TTY).
    pub fn update(&self, row: usize, msg: impl Into<String>) {
        let msg = msg.into();
        let mut st = self.state.lock().unwrap();
        if row >= st.lines.len() {
            return;
        }
        st.lines[row] = msg;
        if self.is_tty {
            let up = st.lines.len() - row;
            let formatted = format_row(st.tags[row], st.tag_width, &st.lines[row]);
            let mut out = io::stdout().lock();
            let _ = write!(out, "\x1b[{up}A\r\x1b[2K{formatted}\x1b[{up}B\r");
            let _ = out.flush();
        }
    }

    /// Mark a phase as finished with its final summary line.
    /// Updates in-place on TTY and prints a single clean line on non-TTY.
    pub fn finish(&self, row: usize, msg: impl Into<String>) {
        let msg = msg.into();
        let mut st = self.state.lock().unwrap();
        if row >= st.lines.len() {
            return;
        }
        st.lines[row] = msg;
        let formatted = format_row(st.tags[row], st.tag_width, &st.lines[row]);
        let mut out = io::stdout().lock();
        if self.is_tty {
            let up = st.lines.len() - row;
            let _ = write!(out, "\x1b[{up}A\r\x1b[2K{formatted}\x1b[{up}B\r");
        } else {
            let _ = writeln!(out, "{formatted}");
        }
        let _ = out.flush();
    }

    /// Print a warning line above the live board without corrupting any phase row.
    pub fn warn(&self, msg: &str) {
        let st = self.state.lock().unwrap();
        let mut out = io::stdout().lock();
        if self.is_tty && !st.lines.is_empty() {
            let n = st.lines.len();
            let _ = write!(out, "\x1b[{n}A\r\x1b[J");
            let _ = writeln!(out, "WARN: {msg}");
            for (tag, line) in st.tags.iter().zip(st.lines.iter()) {
                let _ = writeln!(out, "{}", format_row(tag, st.tag_width, line));
            }
        } else {
            let _ = writeln!(out, "WARN: {msg}");
        }
        let _ = out.flush();
    }
}

fn format_row(tag: &str, tag_width: usize, msg: &str) -> String {
    let pad = tag_width.saturating_sub(tag.len());
    format!("[{tag}]{:pad$} {msg}", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fmt_duration() {
        assert_eq!(fmt_duration(Duration::from_millis(394)), "394ms");
        assert_eq!(fmt_duration(Duration::from_millis(1250)), "1.2s");
        assert_eq!(fmt_duration(Duration::from_secs_f64(69.6664953)), "69.7s");
    }

    #[test]
    fn test_format_row_alignment() {
        assert_eq!(format_row("BSA", 7, "Done"), "[BSA]     Done");
        assert_eq!(format_row("PAK", 7, "Done"), "[PAK]     Done");
        assert_eq!(format_row("LIPSYNC", 7, "Done"), "[LIPSYNC] Done");
    }
}
