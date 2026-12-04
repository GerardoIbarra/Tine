//! Commit graph lane-assignment engine (Fase 2).
//!
//! Each commit row will receive a precomputed `GraphRowLayout` here so `tine-ui`
//! only paints primitives via `gtk::Snapshot` inside a virtualized `GtkListView`.
