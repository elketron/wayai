use smithay::wayland::selection::SelectionTarget;

/// The mime types of the selections Wayland apps own, so the X11 window manager can be told
/// about them when it starts after they were set. smithay offers no way to read them back.
#[derive(Debug, Default)]
pub struct WaylandSelections {
    clipboard: Option<Vec<String>>,
    primary: Option<Vec<String>>,
}

impl WaylandSelections {
    /// Records a Wayland app's selection, or `None` once no Wayland app owns it.
    pub fn set(&mut self, target: SelectionTarget, mime_types: Option<Vec<String>>) {
        match target {
            SelectionTarget::Clipboard => self.clipboard = mime_types,
            SelectionTarget::Primary => self.primary = mime_types,
        }
    }

    /// Every selection a Wayland app owns, with its mime types.
    pub fn owned(&self) -> impl Iterator<Item = (SelectionTarget, &Vec<String>)> {
        let clipboard = self
            .clipboard
            .as_ref()
            .map(|m| (SelectionTarget::Clipboard, m));
        let primary = self.primary.as_ref().map(|m| (SelectionTarget::Primary, m));
        clipboard.into_iter().chain(primary)
    }
}
