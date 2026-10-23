use zbus::zvariant::OwnedObjectPath;

/// One node of the test client's accessibility tree, as `org.a11y.atspi.Accessible`.
pub struct A11yNode {
    pub name: String,
    pub role: String,
    pub showing: bool,
    /// (bus name, object path) of each child.
    pub children: Vec<(String, OwnedObjectPath)>,
}

/// `ATSPI_STATE_VISIBLE` and `ATSPI_STATE_SHOWING`.
const VISIBLE: u32 = 30;
const SHOWING: u32 = 25;

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl A11yNode {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.clone()
    }

    fn get_role_name(&self) -> String {
        self.role.clone()
    }

    fn get_children(&self) -> Vec<(String, OwnedObjectPath)> {
        self.children.clone()
    }

    fn get_state(&self) -> Vec<u32> {
        let low = if self.showing {
            (1 << SHOWING) | (1 << VISIBLE)
        } else {
            0
        };
        vec![low, 0]
    }
}
