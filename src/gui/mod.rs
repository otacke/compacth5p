//! GUI (feature `gui`): one small window around the compaction core.
//!
//! File selector, two checkboxes (unticked by default), a Compact button and a read-only text
//! area with the same report the CLI prints. Compaction runs on a background thread into a temp
//! file; on success a save dialog asks where to store the result.

use crate::cli::derive_output_path;
use crate::h5p::{self, Options};
use crate::report::Report;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufReader, BufWriter};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;
use tempfile::NamedTempFile;

mod window;

/// Open the window (optionally with `initial_file` pre-selected) and return the exit code.
pub fn run(initial_file: Option<PathBuf>) -> i32 {
    // The native file dialogs (rfd, xdg-portal backend on Linux) talk D-Bus via zbus, which
    // needs a Tokio runtime in context. Keep one entered for the lifetime of the window.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Failed to start the async runtime: {e}");
            return 1;
        }
    };
    let _runtime_guard = runtime.enter();

    let config = window::WindowConfig {
        title: "compacth5p",
        size: [600.0, 460.0],
        min_size: [440.0, 340.0],
    };
    let mut app = App::new(initial_file);
    match catch_crash(move || window::run(config, move |ctx| app.update(ctx))) {
        Ok(Ok(())) => 0,
        Err(details) => {
            // The default panic hook has already printed the details to stderr.
            show_error(&format!(
                "compacth5p has crashed. Please report this message:\n\n{details}"
            ));
            101 // Rust's usual exit code after a panic.
        }
        Ok(Err(e)) => {
            let message = format!(
                "Cannot open the window: {e}\n\nWithout a graphical desktop, use the command \
                 line instead (compacth5p --help)."
            );
            eprintln!("{message}");
            show_error(&message);
            1
        }
    }
}

/// compacth5pw.exe has no console, so stderr is invisible there: show a message box as well.
#[cfg(windows)]
fn show_error(message: &str) {
    rfd::MessageDialog::new()
        .set_title("compacth5p")
        .set_description(message)
        .set_level(rfd::MessageLevel::Error)
        .show();
}

#[cfg(not(windows))]
fn show_error(_message: &str) {}

/// Run `f`; if it panics, return the panic's location and message.
///
/// The panic hook only records them. The message box must wait until the event loop is gone,
/// because it would deliver window events to code that is in the middle of panicking.
fn catch_crash<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    thread_local! {
        // Per thread: a panic in the compaction thread is reported in the window instead.
        static DETAILS: RefCell<String> = const { RefCell::new(String::new()) };
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = DETAILS.try_with(|details| details.replace(info.to_string()));
        default_hook(info);
    }));
    // Nothing touched by `f` is used after a panic.
    std::panic::catch_unwind(AssertUnwindSafe(f)).map_err(|_| DETAILS.take())
}

type JobResult = Result<(NamedTempFile, Report), String>;

struct App {
    file: String,
    content: bool,
    libraries: bool,
    log: String,
    job: Option<Receiver<JobResult>>,
    /// Finished result waiting for the save dialog, plus the input path (for the suggested name).
    pending_save: Option<(NamedTempFile, PathBuf)>,
    /// Frames to wait before opening the save dialog, so the report is visible behind it.
    save_delay: u8,
}

impl App {
    fn new(initial_file: Option<PathBuf>) -> Self {
        Self {
            // Absolute, because the working directory changes later (see `start_in`).
            file: initial_file
                .map(|p| std::path::absolute(&p).unwrap_or(p).display().to_string())
                .unwrap_or_default(),
            content: false,
            libraries: false,
            log: String::new(),
            job: None,
            pending_save: None,
            save_delay: 0,
        }
    }

    fn busy(&self) -> bool {
        self.job.is_some() || self.pending_save.is_some()
    }

    fn browse(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("H5P file", &["h5p"]);
        if let Some(dir) = existing_parent(Path::new(self.file.trim())) {
            dialog = start_in(dialog, dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.file = path.display().to_string();
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let path = PathBuf::from(self.file.trim());
        if self.file.trim().is_empty() {
            self.log = "Please choose an H5P file first.".into();
            return;
        }
        if !path.is_file() {
            self.log = format!("File not found: {}", path.display());
            return;
        }
        let path = std::path::absolute(&path).unwrap_or(path);
        self.file = path.display().to_string();
        let opts = Options {
            content: self.content,
            libraries: self.libraries,
            limits: None,
        };
        if !opts.any() {
            self.log = "Please tick at least one option.".into();
            return;
        }

        self.log = format!("Compacting {} …", path.display());
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(compact_to_temp(&path, &opts));
            ctx.request_repaint();
        });
        self.job = Some(rx);
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.job else { return };
        match rx.try_recv() {
            Ok(Ok((tmp, report))) => {
                self.job = None;
                let mut log = report.format();
                for warning in &report.warnings {
                    log.push_str(&format!("Warning: {warning}\n"));
                }
                self.log = log;
                self.pending_save = Some((tmp, PathBuf::from(self.file.trim())));
                self.save_delay = 2;
                ctx.request_repaint();
            }
            Ok(Err(message)) => {
                self.job = None;
                self.log = message;
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                self.log = "Error: compaction stopped unexpectedly.".into();
            }
        }
    }

    fn ask_where_to_save(&mut self, ctx: &egui::Context) {
        if self.pending_save.is_none() {
            return;
        }
        if self.save_delay > 0 {
            self.save_delay -= 1;
            ctx.request_repaint();
            return;
        }
        let Some((tmp, input)) = self.pending_save.take() else {
            return;
        };
        let suggested = derive_output_path(&input);
        let mut dialog = rfd::FileDialog::new()
            .add_filter("H5P file", &["h5p"])
            .set_title("Save the compacted file");
        if let Some(name) = suggested.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        if let Some(dir) = existing_parent(&input) {
            dialog = start_in(dialog, dir);
        }
        // The native dialog asks for confirmation if the chosen file already exists.
        match dialog.save_file() {
            Some(target) => match save(tmp, &target) {
                Ok(()) => self
                    .log
                    .push_str(&format!("\nSaved as: {}\n", target.display())),
                Err(e) => self
                    .log
                    .push_str(&format!("\nCould not save {}: {e}\n", target.display())),
            },
            None => self.log.push_str("\nNot saved (cancelled).\n"),
        }
    }
}

impl App {
    /// Draw one frame.
    fn update(&mut self, ctx: &egui::Context) {
        self.poll_job(ctx);
        self.ask_where_to_save(ctx);

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Make an H5P file smaller");
            ui.add_space(8.0);

            ui.label("H5P file:");
            ui.horizontal(|ui| {
                let button_width = 90.0;
                ui.add_enabled(
                    !self.busy(),
                    egui::TextEdit::singleline(&mut self.file)
                        .hint_text("Choose a .h5p file …")
                        .desired_width(ui.available_width() - button_width),
                );
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Browse…"))
                    .clicked()
                {
                    self.browse();
                }
            });
            ui.add_space(8.0);

            ui.add_enabled_ui(!self.busy(), |ui| {
                ui.checkbox(&mut self.content, "Compact content (-c)")
                    .on_hover_text("Remove duplicate image, audio, video and other files. Safe.");
                ui.checkbox(&mut self.libraries, "Remove libraries (-l)")
                    .on_hover_text(
                        "Much smaller, but the platform you upload to must already have these \
                     H5P libraries installed.",
                    );
            });
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Compact"))
                    .clicked()
                {
                    self.start(ctx);
                }
                if self.job.is_some() {
                    ui.spinner();
                }
            });

            ui.separator();
            ui.label("Result:");
            egui::ScrollArea::vertical().show(ui, |ui| {
                // `&mut &str` makes the text read-only but still selectable. (No clipboard
                // support: it would pull in BSL-1.0 licensed crates on Windows.)
                ui.add(
                    egui::TextEdit::multiline(&mut self.log.as_str())
                        .desired_width(f32::INFINITY)
                        .desired_rows(10),
                );
            });
        });
    }
}

/// Compact `input` into a temp file (normal file permissions, see [`save`]).
fn compact_to_temp(input: &Path, opts: &Options) -> JobResult {
    let file = File::open(input).map_err(|e| format!("Cannot open {}: {e}", input.display()))?;
    let mut tmp = NamedTempFile::new().map_err(|e| format!("Error: {e}"))?;
    let report = h5p::compact(
        BufReader::new(file),
        BufWriter::new(tmp.as_file_mut()),
        opts,
    )
    .map_err(|e| format!("Error: {e}"))?;
    Ok((tmp, report))
}

/// Move the temp file to `target`. Falls back to copying when the temp directory is on another
/// file system (rename is not possible there).
fn save(tmp: NamedTempFile, target: &Path) -> io::Result<()> {
    // Temp files are created with mode 0600; give the result normal file permissions.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o644))?;
    }
    match tmp.persist(target) {
        Ok(_) => Ok(()),
        Err(e) => {
            std::fs::copy(e.file.path(), target)?;
            Ok(()) // the temp file is deleted when `e.file` is dropped
        }
    }
}

/// Let a file dialog start in `dir`. rfd's zenity fallback on Linux ignores `set_directory` and
/// starts in the working directory, so change that as well.
fn start_in(dialog: rfd::FileDialog, dir: &Path) -> rfd::FileDialog {
    let _ = std::env::set_current_dir(dir);
    dialog.set_directory(dir)
}

fn existing_parent(path: &Path) -> Option<&Path> {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_and_save_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/column-12594.h5p");
        let opts = Options {
            content: true,
            libraries: true,
            limits: None,
        };
        let (tmp, report) = compact_to_temp(&fixture, &opts).unwrap();
        assert_eq!(report.libraries_removed, 5);
        assert_eq!(report.duplicates_removed, 2);

        let target = dir.path().join("out.h5p");
        save(tmp, &target).unwrap();
        assert_eq!(
            std::fs::metadata(&target).unwrap().len(),
            report.output_size
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o644);
        }
    }

    #[test]
    fn crash_details_have_location_and_message() {
        assert_eq!(catch_crash(|| 7), Ok(7));
        let details = catch_crash(|| -> () { panic!("no OpenGL") }).unwrap_err();
        assert!(details.contains("mod.rs"), "{details}");
        assert!(details.contains("no OpenGL"), "{details}");
    }

    #[test]
    fn missing_input_is_a_readable_error() {
        let opts = Options {
            content: true,
            libraries: false,
            limits: None,
        };
        let err = compact_to_temp(Path::new("/nonexistent/x.h5p"), &opts).unwrap_err();
        assert!(err.starts_with("Cannot open"));
    }
}
