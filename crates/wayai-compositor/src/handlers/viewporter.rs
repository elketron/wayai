//! `wp_viewporter`: lets clients crop and scale their buffers. Smithay applies viewports
//! when rendering, so this only registers the global. The Wayland toolkit in `JetBrains`
//! IDEs such as Android Studio requires it.

use smithay::delegate_viewporter;

use crate::state::State;

delegate_viewporter!(State);
