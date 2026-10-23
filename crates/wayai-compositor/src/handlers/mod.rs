//! Protocol handler trait impls for [`crate::state::State`], one protocol per file. Each file
//! holds impls for `State` only.

mod compositor;
mod dmabuf;
mod output;
mod seat;
mod selection;
mod shm;
mod viewporter;
mod xdg_shell;
mod xwayland_shell;
mod xwm;
