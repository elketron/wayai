use wayai_core::Resolution;

#[derive(Debug, Clone, Default)]
pub struct CompositorConfig {
    /// Size of the virtual output.
    pub resolution: Resolution,
    /// Wayland socket name inside `XDG_RUNTIME_DIR`. `None` picks a free `wayland-N`.
    pub socket_name: Option<String>,
    /// Start Xwayland so X11 apps can run. If it cannot start, wayai runs Wayland-only.
    pub xwayland: bool,
}
