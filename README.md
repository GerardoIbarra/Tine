# Tine

> Cliente Git nativo, rápido y minimalista para Linux, inspirado en [Fork](https://git-fork.com/) y construido con **Rust**, **GTK 4** y **Libadwaita**.

*(Nombre sugerido: **Tine** — una púa de un tenedor / fork. Alternativas: **Graft**, **Prong**.)*

---

## Objetivo del proyecto

Ofrecer en Linux la experiencia que hace grande a Fork en macOS/Windows:
- **Arranque instantáneo** y consumo mínimo de RAM (sin Electron ni WebViews).
- **Integración nativa** con el escritorio Linux (GTK 4 + Libadwaita, tema oscuro/claro automático, atajos nativos).
- **Flujo Git visual sin fricción:** grafo de commits claro, staging por archivo/hunk/línea, diffs rápidos y operaciones seguras.

---

## Stack tecnológico

| Capa | Tecnología | Por qué |
| --- | --- | --- |
| Lenguaje | **Rust** | Rendimiento nativo, seguridad de memoria, concurrencia sin data races. |
| UI | **GTK 4 + Libadwaita (`gtk4-rs`, `libadwaita`)** | 100% nativo en Linux, acelerado por GPU (GSK), bajo consumo. |
| Declaración de vistas | **Blueprint (`.blp`)** | Sintaxis limpia y legible que compila a GTK `.ui` templates. |
| Diffs y código | **GtkSourceView 5 (`sourceview5`)** | Resaltado de sintaxis nativo y soporte de esquemas de color. |
| Grafo de commits | **`GtkListView` + `GtkSnapshot`** | Lista virtualizada (soporta +100k commits) con trazado de ramas acelerado por GPU. |
| Motor Git (Híbrido) | **`gix` (gitoxide) + `git` CLI** | Lectura ultrarrápida en memoria + compatibilidad total con SSH, GPG, hooks y LFS al escribir. |
| Concurrencia | **`tokio` + `async-channel` + `glib`** | La UI nunca se congela; todo I/O de Git corre fuera del hilo principal. |
| File Watching | **`notify`** | Detecta cambios en `.git/` y working tree con debounce automático. |
| Empaquetado | **Flatpak + Cargo** | Distribución estándar y aislada en cualquier distro Linux. |

---

## Arquitectura

La aplicación sigue una arquitectura **desacoplada en capas** con flujo unidireccional de datos. El núcleo Git (`tine-core`) no tiene ninguna dependencia de GTK, lo que permite probar la lógica y el algoritmo del grafo con `cargo test` sin levantar interfaz gráfica.

```mermaid
flowchart TD
    subgraph UI["tine-ui (Hilo Principal — GLib / GTK4)"]
        Win["AdwApplicationWindow"]
        Sidebar["SidebarView\n(Branches, Tags, Remotes, Stashes)"]
        Graph["CommitGraphView\n(GtkListView + GtkSnapshot)"]
        Diff["DiffView\n(GtkSourceView 5 + Hunk Staging)"]
        Status["WorkingTreeView\n(Staged / Unstaged)"]
        Store["AppState / RepoStore"]
    end

    subgraph Bridge["Canal Asíncrono"]
        CmdCh["Command Channel\n(UI -> Worker)"]
        EvtCh["Event Channel\n(Worker -> glib::spawn_future_local)"]
    end

    subgraph Core["tine-core (Tokio Worker Pool)"]
        Service["RepoService"]
        Layout["GraphLayoutEngine\n(Cálculo de carriles y colores)"]
        Reader["GitReader\n(gix: log, status, diff, refs)"]
        Runner["GitCliRunner\n(git: commit, push, pull, rebase)"]
        Watcher["FsWatcher\n(notify + debounce)"]
    end

    Win --> Sidebar & Graph & Diff & Status
    Store --> Sidebar & Graph & Diff & Status
    UI -- "RepoCommand" --> CmdCh
    CmdCh --> Service
    Service --> Reader & Runner & Layout
    Watcher -- "FsChanged" --> Service
    Service -- "RepoEvent" --> EvtCh
    EvtCh --> Store
```

### Decisiones clave de arquitectura

1. **Motor Git híbrido (el secreto de los clientes rápidos):**
   - **Lectura (`gix`):** Abrir repos, recorrer el historial, calcular diffs y listar ramas se hace directo en Rust sin levantar procesos hijos por cada operación.
   - **Escritura y red (`git` CLI):** `commit`, `fetch`, `pull`, `push`, `merge`, `rebase` y `apply` (para staging de hunks) se ejecutan invocando el binario `git` del sistema. Esto garantiza compatibilidad automática con `ssh-agent`, firmas GPG, credential helpers, git hooks y `.gitconfig` del usuario.

2. **UI siempre a 60 FPS:**
   - El hilo principal de GTK **nunca** ejecuta operaciones de disco ni red.
   - Cada acción de usuario envía un `RepoCommand` al worker pool (`tokio`).
   - El worker responde con `RepoEvent` hacia el `MainContext` de GLib para actualizar el `GListStore` que alimenta las vistas virtualizadas.

3. **Grafo de commits virtualizado:**
   - En lugar de dibujar un canvas gigante para todo el historial, cada fila de `GtkListView` recibe un `GraphRowLayout` precalculado por `tine-core` (qué líneas pasan, qué nodo se dibuja, qué ramas se unen o bifurcan) y lo pinta con `gtk::Snapshot`.

---

## Estructura del repositorio (Cargo Workspace)

```text
tine/
├── Cargo.toml                  # Workspace root
├── data/
│   ├── icons/                  # Íconos SVG de la app
│   ├── ui/                     # Plantillas Blueprint (.blp)
│   └── io.github.user.Tine.desktop.in
├── build-aux/
│   └── flatpak/                # Manifiesto Flatpak para desarrollo y release
└── crates/
    ├── tine-core/              # Lógica pura de Git y grafo (0% GTK)
    │   └── src/
    │       ├── model/          # Commit, Branch, DiffFile, DiffHunk, FileStatus
    │       ├── git/
    │       │   ├── reader.rs   # Lectura rápida con gix
    │       │   └── cli.rs      # Operaciones de escritura/red con git CLI
    │       ├── graph/          # Algoritmo de asignación de carriles (lanes)
    │       └── watcher.rs      # Observador del repo con debounce
    ├── tine-ui/                # Widgets GTK4 / Libadwaita
    │   └── src/
    │       ├── window.rs       # AdwApplicationWindow + pestañas por repo
    │       ├── sidebar.rs      # Árbol de ramas, remotes, tags, stashes
    │       ├── graph_view.rs   # GtkListView + dibujo del grafo
    │       ├── diff_view.rs    # Visor de diff + botones Stage/Discard Hunk
    │       └── working_tree.rs # Panel de cambios locales y caja de commit
    └── tine-app/               # Punto de entrada binario y configuración
        └── src/main.rs
```

---

## Roadmap por fases (ritmo de tiempos libres)

- [x] **Fase 0 — Skeleton:** Cargo workspace, ventana `AdwApplicationWindow` con Blueprint, abrir carpeta de repo local, `RepoService` asíncrono, persistencia XDG de repos recientes, CI en Debian 12 y manifiesto Flatpak.
- [ ] **Fase 1 — Solo lectura (layout estilo Fork):** Leer historial con `gix`, listar ramas/remotes/tags en sidebar con filtro, mostrar commits en `GtkListView` con badges de refs e inspector inferior (`Commit` / `Changes` / `File Tree`).
- [ ] **Fase 2 — Grafo de commits + Statistics:** Algoritmo de carriles en `tine-core` + renderizado con `gtk::Snapshot`, y vista de **Estadísticas del repositorio** (gráficas Cairo, `.mailmap`/normalización de autores, filtro de bots, presets y rango de fechas, filtro por rama/autor/ruta y `--no-merges`).
- [ ] **Fase 3 — Flujo diario (MVP):** Working tree (staged/unstaged), stage/unstage por archivo y por hunk, commit/amend, checkout y creación de ramas.
- [ ] **Fase 4 — Remotes y watcher:** Fetch, pull, push con barra de progreso + auto-refresh al detectar cambios externos.
- [ ] **Fase 5 — Features pro (estilo Fork):** Interactive rebase visual, stashes, Quick Launch (`Ctrl+K`), búsqueda rápida de commits y soporte multi-pestaña (`Adw.TabBar`).

---

## Requisitos de desarrollo (Linux)

```bash
# Toolchain de Rust
rustup update stable

# Dependencias del sistema (ejemplo Fedora)
sudo dnf install gtk4-devel libadwaita-devel gtksourceview5-devel blueprint-compiler

# Dependencias del sistema (ejemplo Ubuntu/Debian 13+)
sudo apt install build-essential pkg-config libssl-dev libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev blueprint-compiler
```

> **¿Usas Debian 12 (Bookworm) o Flatpak?** Sigue la guía paso a paso en [`docs/DEV_DEBIAN12.md`](docs/DEV_DEBIAN12.md) (incluye `scripts/setup-debian12.sh` y el manifiesto Flatpak en `build-aux/flatpak/io.github.gerardoibarra.Tine.Devel.yml`).

```bash
# Ejecutar en modo desarrollo
cargo run -p tine-app

# Correr tests del core (sin necesidad de entorno gráfico)
cargo test -p tine-core
```
