# _compacth5p_
_compacth5p_ is a tool you can use to make H5P files smaller, so they take up less space when sharing them. _compacth5p_ removes what can be removed. It never changes your original file; it always writes a new file next to it.

Example: a 642 KB file became 19 KB (97 % smaller).

![The compacth5p window after compacting a file](docs/images/gui-4-done.png)

You have three different ways of using _compacth5p_

1) command line tool
2) tool with a graphical user interface
3) as a web service

## Download
Go to the [download page](https://github.com/otacke/compacth5p/releases/latest) and download the file for your computer:

| Your computer                                               | File to download                         |
| ----------------------------------------------------------- | ---------------------------------------- |
| Windows (most PCs)                                          | `compacth5p-windows-x64.zip`             |
| Windows on ARM (Surface Pro X, Snapdragon PCs)              | `compacth5p-windows-arm64.zip`           |
| Mac with Apple chip (M1, M2, M3, M4, …)                     | `compacth5p-macos-apple-silicon.tar.gz`  |
| Mac with Intel chip                                         | `compacth5p-macos-intel.tar.gz`          |
| Linux (most PCs)                                            | `compacth5p-linux-x64.tar.gz`            |
| Linux on ARM (Raspberry Pi 4/5 with 64-bit system)          | `compacth5p-linux-arm64.tar.gz`          |
| Linux server, no window (command line and web service only) | `compacth5p-linux-x64-cli-static.tar.gz` |

**Which one do I have?**

- **Windows:** open *Settings → System → About*. Under *System type*, "x64-based processor" means `windows-x64`, "ARM-based processor" means `windows-arm64`.
- **Mac:** click the Apple menu → *About This Mac*. If it says *Chip: Apple M…*, take `apple-silicon`. If it says *Processor: … Intel …*, take `intel`.
- **Linux:** open a terminal and type `uname -m`. `x86_64` means `x64`, `aarch64` means `arm64`.


## Which option should I use?
The tool (so far) offers two options:

1) **Compact content**: You can compact to remove identical files that may be in the package more than once. This will happen if you, for instance, upload the same image multiple times. It's technically not necessary though, and removing identical files and updating the respective content parameters in the file is absolutely safe.

2) **Remove libraries**: You can remove H5P libraries which are used by the content types within the H5P file. This will usually make files much smaller. However, if you have removed libraries from the file, uploading to another platform may fail. This is not a flaw of _compacth5p_, but stems from how H5P works. In order for the upload to work, the target platform must already contain the libraries that the H5P file would have shipped in the respective library version. If uploading fails, the platform will show an error message that mentions a missing library or content type, for example *"Missing required library H5P.MultiChoice 1.16"*. In this case, upload the file without "Remove libraries" instead. If you then still get the same message, this means that the target platform lacks the library and could install it from the file, but only an admin is allowed to do that. You would then need to ask an admin to upload the content type libraries first.

## First start
Please note that the program is not signed with a paid certificate, so Windows and macOS will warn you the first time. This is expected.

### Windows
1. Right-click the downloaded `.zip` file → *Extract All…* → *Extract*.
2. Open the extracted folder. It contains two programs:
   - **`compacth5pw.exe`** — the window. **Double-click this one.**
   - `compacth5p.exe` — the command line version ([see details](#using-the-command-line)).
3. If a blue box says *"Windows protected your PC"*: click **More info**, then **Run anyway**.

### macOS
1. Double-click the downloaded file to unpack it (Safari may already have done this). You get a folder with the program `compacth5p` in it.
2. Open the **Terminal** app (press <kbd>Cmd</kbd> + <kbd>Space</kbd>, type `Terminal`, press <kbd>Enter</kbd>).
3. Type `cd ` (with a space at the end), drag the unpacked folder into the Terminal window, and press <kbd>Enter</kbd>.
4. Type the following and press <kbd>Enter</kbd>:

```bash
./compacth5p --gui
```

5. If macOS says *"Apple could not verify "compacth5p" is free of malware…"* (on older versions: *"cannot be opened because the developer cannot be verified"*): click *Done* (on older versions: *Cancel*), not *Move to Trash*. Then open *System Settings → Privacy & Security*, scroll down and click **Open Anyway** next to "compacth5p". Then repeat step 4 and click *Open*.

On a Mac, the window always has to be started this way (steps 2 to 4). Double-clicking is not possible.

### Linux
1. Unpack the downloaded file (right-click → *Extract Here*, or `tar xzf compacth5p-linux-x64.tar.gz`).
2. Double-click `compacth5p` in the unpacked folder. If nothing happens, right-click it and look for *Run as a Program* or *Properties → Permissions → Allow executing file as program*. Or start it from a terminal in that folder with `./compacth5p --gui`.


## Using the window
**Choose your file.** Clicking **Browse…** opens a file dialog; you can pick your `.h5p` file there. You can also type or paste the full path into the field.

![Empty window with a file chosen](docs/images/gui-1-start.png)

**Tick what you want.** Both boxes are empty at the start. You can tick **Compact content**, and also **Remove libraries** if that is safe for you ([see details](#remove-libraries)). Note that you can hold the mouse over a box to see a short explanation.

![Both options ticked](docs/images/gui-2-options.png)

**Click Compact.** Clicking **Compact** starts the compaction. It will take a few seconds for big files. Note that the controls are disabled while a compaction is running.

![The save window suggests my-quiz-compacted.h5p](docs/images/gui-3-save.png)

**Save.** A window will ask you where to save the smaller file. By default, the suggested name is your file name with `-compacted` added, in the same folder as the original. Click **Save** (or *OK*).

![Result: 97 % smaller, saved as my-quiz-compacted.h5p](docs/images/gui-4-done.png)

**Read the result.** The window shows how much smaller the file got and where it was saved. You can upload this new file to your platform.


## Using the command line
The command line can be useful if you have many files or want to automate things.

**Open a terminal in the program folder:**

- **Windows:** open the folder in Explorer, click into the address bar, type `cmd`, press <kbd>Enter</kbd>.
- **macOS:** see the [macOS steps](#macos) under First start, 2 and 3.
- **Linux:** right-click inside the folder → *Open in Terminal*.

**Examples.** Note that on Windows, you can leave out the `./` at the start.

| What you want                                 | Type this                                |
| --------------------------------------------- | ---------------------------------------- |
| Remove duplicate files                        | `./compacth5p -c myfile.h5p`             |
| Remove libraries                              | `./compacth5p -l myfile.h5p`             |
| Both                                          | `./compacth5p -c -l myfile.h5p`          |
| Choose the name of the new file               | `./compacth5p -c myfile.h5p smaller.h5p` |
| Overwrite an existing new file without asking | `./compacth5p -c -f myfile.h5p`          |
| Show all options                              | `./compacth5p --help`                    |

The new file is saved next to the original as `myfile-compacted.h5p`, unless you give a name. If your file is in another folder, type the full path, or drag the file into the terminal window. Put paths with spaces in quotes: `./compacth5p -c "My Quiz.h5p"`.

Example output:

```text
Input:  642,431 bytes
Output: 19,094 bytes (97.0% smaller)
2 files could be removed as duplicates.
5 libraries have been removed. Note that the platform that this file is supposed to be uploaded to needs to have these libraries installed already in their respective major/minor version, or the file cannot be uploaded.
```


## Problems and questions
**The upload fails after "Remove libraries".**
Please note that your platform does not have the needed content type. You can upload a version made with "Compact content" only, or ask your platform administrator to install the content type. [See details](#remove-libraries).

**Is my original file changed?**
No. _compacth5p_ always writes a new file.

**The file did not get smaller (or only a little).**
"Compact content" only helps if the same file is in the package more than once. If there are no duplicates, nothing can be removed. You can try "Remove libraries" if that is safe for you.

**"File not found".**
Check the spelling of the path. On the command line, put paths with spaces in quotes, or drag the file into the terminal window instead of typing.

**"Please tick at least one option."**
Tick "Compact content", "Remove libraries", or both.

**"not a readable zip/H5P file" or "not an H5P package".**
The file is damaged or is not an H5P package. Try to download or export it again.

**Linux: the save window does not appear and the result says "Not saved (cancelled)".**
Your system has no file chooser service. You can install `xdg-desktop-portal` (plus `xdg-desktop-portal-gtk` or `xdg-desktop-portal-kde`), or `zenity`, with your package manager.

**Linux: "Cannot open the window".**
_compacth5p_ was started without a desktop (for example over SSH). Use the command line instead ([see details](#using-the-command-line)).

**Windows: "Cannot open the window: this computer only offers OpenGL 1.1 …".**
The window needs OpenGL 2.0 or newer, which usually comes with the driver for your graphics card. Install the driver from the manufacturer (for example Intel, AMD or NVIDIA) and try again. In virtual machines and remote desktop sessions, OpenGL is often not available. You can use the command line instead ([see details](#using-the-command-line)).

**Windows: a black window appears and closes, or shows help text.**
You started `compacth5p.exe`, the command line version. Double-click `compacth5pw.exe` instead.


## For developers
### Build and test
Requires Rust 1.85 or newer (the version is pinned in `rust-toolchain.toml`).

```bash
cargo build --release                          # with GUI → target/release/compacth5p (+ compacth5pw on Windows)
cargo build --release --no-default-features     # CLI and web service only, no GUI dependencies
cargo test
```

Note that on Linux, the GUI needs OpenGL (Mesa) and X11 or Wayland at run time; nothing extra is needed to build it.

### Web service
```bash
compacth5p serve --bind 127.0.0.1:8080
```

`POST /compact` with a multipart form:

| Field       | Value                                           |
| ----------- | ----------------------------------------------- |
| `file`      | the `.h5p` file                                 |
| `content`   | `true`/`false` (also `1/0`, `yes/no`, `on/off`) |
| `libraries` | `true`/`false` (same values)                    |

```bash
curl -sS -D - -o out.h5p \
  -F file=@myfile.h5p -F content=true -F libraries=true \
  http://127.0.0.1:8080/compact
```

- **200** — the compacted file, with `Content-Disposition` (file name) and the report in the headers `X-Libraries-Removed`, `X-Duplicates-Removed`, `X-Input-Size`, `X-Output-Size`, `X-Reduction-Percent`.
- **400** — JSON error (missing file, no option chosen, invalid or corrupt package).
- **413** — upload or package too large.

Options: `--max-upload-mb` (default 512), `--max-uncompressed-mb` (2048) and `--max-entries` (10000) protect against oversized uploads and zip bombs. `--cors-origin` allows browser frontends on other origins (one origin, a comma-separated list, or `*`; default: no CORS headers). Nothing is stored on the server: uploads go to temporary files that are deleted after each request. The default address only accepts connections from the same machine; use `0.0.0.0:PORT` to listen on all interfaces (put it behind a reverse proxy with TLS for public use).

### Exit codes
`0` success, `1` error, `2` aborted or output file exists (non-interactive use without `--force`).

### License
_compacth5p_ is released under the [MIT license](LICENSE). Release archives include `THIRD_PARTY_LICENSES.html` with the licenses of all dependencies.
