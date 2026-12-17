# Edit configuration (unreleased)

Choose **Configuration** in the header, even when WSL is stopped. The editor compares memory and processor settings for the [WSL 2 VM](https://learn.microsoft.com/en-us/windows/wsl/wsl-config) and [container sessions](https://learn.microsoft.com/en-us/windows/wsl/wsl-container-settings). It reads the files directly on Windows. Opening the editor and saving changes leave running workloads alone.

Edit either file as text. **Insert example** fills an empty pane. **Create file** or **Save** writes only that pane, and **Ctrl+S** saves the focused editor. The editor checks INI structure and YAML syntax. Check individual values against the Microsoft references above. If another program changes a file, copy any edits you need before reloading it.

VM settings apply after WSL fully stops and starts again. Container CPU and memory settings apply to new sessions. Browser preview uses sample files and keeps changes in memory until page reload.

## Tauri commands

| Command | Arguments | Returns | Notes |
| --- | --- | --- | --- |
| `read_config` | `{ file }` | `ConfigDocument` | Reads one Windows configuration file. Missing files return empty text and a null revision. |
| `save_config` | `{ file, revision, text }` | `ConfigDocument` | Saves one revision and returns the new baseline. A null revision can only create a file. |

## Configuration files

Rust resolves `wsl` to `%USERPROFILE%\.wslconfig` and `wslc` to `%LOCALAPPDATA%\wslc\settings.yaml`. The commands accept no other selectors, run no CLI and grant no general filesystem access to the webview.

```ts
interface ConfigDocument {
  text: string;
  revision: string | null;
}
```

The revision is the SHA-256 digest of the original bytes. The editor receives LF text without a UTF-8 BOM. Saves restore an existing BOM and use CRLF for new files or files containing CRLF. Files must be regular UTF-8 text up to 256 KiB. Linked files and linked immediate parent directories are rejected.

The editor checks syntax without reserializing the parsed settings. Saves compare the revision, stage a temporary file in the destination directory, recheck the original and then replace it. A failed check leaves the draft available for copying. Each pane loads and saves independently.
