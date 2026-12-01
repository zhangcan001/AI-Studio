# Third-Party Open-Source Software Notices

AI Studio incorporates open-source software components governed by their respective licenses:

## Desktop Runtime & Backend (Rust)
- **Tauri 2** (`tauri`, `tauri-build`, `tauri-plugin-dialog`, `tauri-plugin-opener`, `tauri-plugin-single-instance`) — Apache-2.0 / MIT
- **Tokio** (`tokio`, `tokio-tungstenite`) — MIT
- **SQLx** (`sqlx`, SQLite driver) — Apache-2.0 / MIT
- **Reqwest** (`reqwest`, `rustls`) — Apache-2.0 / MIT
- **Serde** (`serde`, `serde_json`, `yaml_serde`) — Apache-2.0 / MIT
- **image** (`image`, `png`, `jpeg`, `webp`) — Apache-2.0 / MIT
- **zip** (`zip`) — MIT
- **tracing** (`tracing`, `tracing-subscriber`, `tracing-appender`) — MIT
- **chrono** / **uuid** / **sha2** / **url** / **windows-sys** — Apache-2.0 / MIT

## User Interface (TypeScript / Web)
- **React & React DOM** (`react`, `react-dom`) — MIT
- **Zustand** (`zustand`) — MIT
- **Vite** (`vite`) — MIT

## External Local Tools (Optional, User-Installed)
- **ComfyUI** — Operated locally or remotely by the user under its respective license.
- **FFmpeg / FFprobe** — Invoked externally if installed on the user's system; not statically linked into AI Studio.
