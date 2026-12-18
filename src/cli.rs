//! Command-line shell: argument parsing, validation, overwrite handling, output writing.

use crate::h5p::{self, Limits, Options};
use crate::report::Report;
use crate::serve;
use clap::{CommandFactory, Parser, Subcommand};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, IsTerminal, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

const MB: u64 = 1024 * 1024;

/// Success.
pub const EXIT_OK: i32 = 0;
/// Error: invalid input, I/O failure, ...
pub const EXIT_ERROR: i32 = 1;
/// Aborted by the user, or output exists and may not be overwritten.
pub const EXIT_ABORTED: i32 = 2;

const STRUCTURE_HELP: &str = "\
Expected .h5p structure:
  h5p.json          Package definition
  content/
    content.json    Content and parameters
    images/ ...     (optional) files referenced in content.json
  <Library>/        H5P library folders (contain library.json), e.g. H5P.MultiChoice-1.16

Exit codes: 0 success, 1 error, 2 aborted / output exists";

#[derive(Parser, Debug)]
#[command(
    name = "compacth5p",
    version,
    about = "Compact H5P files by removing duplicate content files and libraries",
    after_help = STRUCTURE_HELP,
    // `compacth5p serve ...` is the subcommand; a file literally named "serve" needs "./serve".
    args_conflicts_with_subcommands = true
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Compact the content: remove duplicate files referenced in content/content.json
    #[arg(short = 'c', long = "content")]
    content: bool,
    /// Remove all library folders (the target platform must have them installed)
    #[arg(short = 'l', long = "libraries")]
    libraries: bool,
    /// Overwrite an existing output file without asking
    #[arg(short = 'f', long = "force")]
    force: bool,
    /// Open the window (GUI) instead; FILE, if given, is pre-selected
    #[arg(long, conflicts_with_all = ["content", "libraries", "force", "output"])]
    gui: bool,
    /// The H5P file to compact
    file: Option<PathBuf>,
    /// Output file (default: <name>-compacted.h5p next to FILE)
    output: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Run as a web service: POST /compact with a multipart form (file, content, libraries)
    Serve(ServeArgs),
}

#[derive(clap::Args, Debug)]
struct ServeArgs {
    /// Address and port to listen on (use 0.0.0.0:PORT to accept connections from other machines)
    #[arg(long, default_value = "127.0.0.1:8080")]
    bind: SocketAddr,
    /// Maximum upload size in MB
    #[arg(long, default_value_t = 512)]
    max_upload_mb: u64,
    /// Maximum total uncompressed size of an uploaded package in MB (zip-bomb protection)
    #[arg(long, default_value_t = 2048)]
    max_uncompressed_mb: u64,
    /// Maximum number of files in an uploaded package (zip-bomb protection)
    #[arg(long, default_value_t = 10_000)]
    max_entries: usize,
    /// Allowed CORS origin(s) for browser frontends, comma-separated, or "*".
    /// Default: no CORS headers (only same-origin or non-browser clients)
    #[arg(long)]
    cors_origin: Option<String>,
}

fn run_serve(args: ServeArgs) -> i32 {
    let config = serve::Config {
        max_upload: usize::try_from(args.max_upload_mb.saturating_mul(MB)).unwrap_or(usize::MAX),
        limits: Limits {
            max_entries: args.max_entries,
            max_uncompressed: args.max_uncompressed_mb.saturating_mul(MB),
        },
        cors_origin: args.cors_origin,
    };
    serve::run(args.bind, config)
}

fn run_gui(file: Option<PathBuf>) -> i32 {
    #[cfg(feature = "gui")]
    {
        crate::gui::run(file)
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = file;
        eprintln!(
            "This build of compacth5p has no window (GUI). Use the command line; see --help."
        );
        EXIT_ERROR
    }
}

/// True if this process is the only one attached to its console — i.e. `compacth5p.exe` was
/// started by double-click and Windows created a console just for it.
#[cfg(windows)]
fn owns_console_alone() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleProcessList;
    let mut ids = [0u32; 2];
    // SAFETY: the buffer is valid for `ids.len()` elements.
    let count = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
    count == 1
}

#[cfg(not(windows))]
fn owns_console_alone() -> bool {
    false
}

/// Run the CLI and return the process exit code.
pub fn run() -> i32 {
    let args = match Args::try_parse() {
        Ok(args) => args,
        Err(e) => {
            let _ = e.print();
            // --help / --version are "errors" for clap but successful for us. Other parse
            // errors map to 1 (clap's default 2 is reserved for "aborted").
            return if e.use_stderr() { EXIT_ERROR } else { EXIT_OK };
        }
    };

    match args.command {
        Some(Command::Serve(serve_args)) => return run_serve(serve_args),
        None => {}
    }

    if args.gui {
        return run_gui(args.file);
    }

    let Some(file) = args.file else {
        // No arguments and no terminal at all: started by double-click (e.g. on Linux).
        if cfg!(feature = "gui") && !io::stdin().is_terminal() && !io::stdout().is_terminal() {
            return run_gui(None);
        }
        let _ = Args::command().print_help();
        println!();
        if owns_console_alone() {
            // compacth5p.exe was double-clicked: its console would vanish immediately.
            println!("Tip: double-click compacth5pw.exe to use the window version.");
            print!("Press Enter to close this window.");
            let _ = io::stdout().flush();
            let _ = io::stdin().lock().read_line(&mut String::new());
        }
        return EXIT_OK;
    };

    let opts = Options {
        content: args.content,
        libraries: args.libraries,
        limits: None,
    };
    if !opts.any() {
        eprintln!("At least one of -c/--content or -l/--libraries must be chosen.");
        return EXIT_ERROR;
    }
    if !file.exists() {
        eprintln!("File not found: {}", file.display());
        return EXIT_ERROR;
    }
    if !file.is_file() {
        eprintln!("Not a file: {}", file.display());
        return EXIT_ERROR;
    }

    let output = args.output.unwrap_or_else(|| derive_output_path(&file));
    if output.is_dir() {
        eprintln!("Output path is a directory: {}", output.display());
        return EXIT_ERROR;
    }
    if output.exists() && !args.force {
        if !io::stdin().is_terminal() {
            eprintln!(
                "Output file exists: {}. Use --force to overwrite.",
                output.display()
            );
            return EXIT_ABORTED;
        }
        if !confirm_overwrite(&output) {
            println!("Aborted, output not written.");
            return EXIT_ABORTED;
        }
    }

    match write_compacted(&file, &output, &opts) {
        Ok(report) => {
            print!("{}", report.format());
            for warning in &report.warnings {
                eprintln!("Warning: {warning}");
            }
            EXIT_OK
        }
        Err(e) => {
            eprintln!("Error: {e}");
            EXIT_ERROR
        }
    }
}

/// Compact `input` into a temp file next to `output`, then rename it into place. A failed
/// run leaves no partial file behind, and `output` may be the same path as `input`.
fn write_compacted(
    input: &Path,
    output: &Path,
    opts: &Options,
) -> Result<Report, Box<dyn std::error::Error>> {
    let dir = match output.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let mut tmp = tempfile::Builder::new()
        .prefix(".compacth5p-")
        .suffix(".tmp")
        .tempfile_in(dir)?;

    // The input file is moved into `compact` and closed when it returns, before the rename
    // (Windows cannot replace a file that is still open).
    let reader = BufReader::new(File::open(input)?);
    let report = h5p::compact(reader, BufWriter::new(tmp.as_file_mut()), opts)?;

    // Temp files are created with mode 0600; give the result normal file permissions
    // (or keep those of the file being replaced).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::metadata(output)
            .map(|m| m.permissions())
            .unwrap_or_else(|_| std::fs::Permissions::from_mode(0o644));
        std::fs::set_permissions(tmp.path(), perms)?;
    }

    tmp.persist(output)?;
    Ok(report)
}

/// `foo.h5p` -> `foo-compacted.h5p`; `foo` -> `foo-compacted` (same directory).
pub fn derive_output_path(file: &Path) -> PathBuf {
    let stem = file.file_stem().unwrap_or(file.as_os_str());
    let mut name = stem.to_os_string();
    name.push("-compacted");
    if let Some(ext) = file.extension() {
        name.push(".");
        name.push(ext);
    }
    file.with_file_name(name)
}

/// Ask `Replace <file>? [y/N]`. Only `y`/`yes` counts as consent; EOF or errors mean no.
fn confirm_overwrite(path: &Path) -> bool {
    print!("Replace {}? [y/N] ", path.display());
    let _ = io::stdout().flush();
    let mut answer = String::new();
    match io::stdin().lock().read_line(&mut answer) {
        Ok(n) if n > 0 => matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_path_derivation() {
        assert_eq!(
            derive_output_path(Path::new("foo.h5p")),
            PathBuf::from("foo-compacted.h5p")
        );
        assert_eq!(
            derive_output_path(Path::new("dir/foo.h5p")),
            PathBuf::from("dir/foo-compacted.h5p")
        );
        assert_eq!(
            derive_output_path(Path::new("/tmp/foo.h5p")),
            PathBuf::from("/tmp/foo-compacted.h5p")
        );
        assert_eq!(
            derive_output_path(Path::new("foo")),
            PathBuf::from("foo-compacted")
        );
        assert_eq!(
            derive_output_path(Path::new("my.file.h5p")),
            PathBuf::from("my.file-compacted.h5p")
        );
    }
}
