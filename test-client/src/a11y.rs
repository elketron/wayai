//! `--a11y`: the test client publishes a small accessibility tree on the bus in
//! `AT_SPI_BUS_ADDRESS`, like a toolkit would: buttons "Red", "Green" and "Blue" over the
//! pattern's quadrants of the same colors, and a "Hidden" button that is not showing.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

use crate::a11y_box::A11yBox;
use crate::a11y_node::A11yNode;

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const FRAME: &str = "/test/frame";
/// (path, name, quadrant (right, bottom), showing)
const BUTTONS: [(&str, &str, (bool, bool), bool); 4] = [
    ("/test/red", "Red", (false, false), true),
    ("/test/green", "Green", (true, false), true),
    ("/test/blue", "Blue", (false, true), true),
    ("/test/hidden", "Hidden", (true, true), false),
];

/// Serves the tree on a background thread for as long as the process runs. `size` is the
/// window size, kept up to date by the client.
pub fn serve(size: Arc<Mutex<(u32, u32)>>) -> Result<()> {
    let address = std::env::var("AT_SPI_BUS_ADDRESS").context("AT_SPI_BUS_ADDRESS is not set")?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("start a runtime for the accessibility tree")?;
    let connection = runtime.block_on(publish(&address, size))?;
    std::thread::spawn(move || {
        // Serving happens inside zbus; this keeps the runtime and connection alive.
        runtime.block_on(std::future::pending::<()>());
        drop(connection);
    });
    Ok(())
}

async fn publish(address: &str, size: Arc<Mutex<(u32, u32)>>) -> Result<zbus::Connection> {
    let connection = zbus::connection::Builder::address(address)?.build().await?;
    let bus = connection
        .unique_name()
        .context("the bus gave no name")?
        .to_string();
    let child = |path: &str| -> Result<(String, OwnedObjectPath)> {
        Ok((bus.clone(), OwnedObjectPath::try_from(path)?))
    };
    let server = connection.object_server();
    let root = A11yNode {
        name: "test-client".to_owned(),
        role: "application".to_owned(),
        showing: false,
        children: vec![child(FRAME)?],
    };
    server.at(ROOT, root).await?;
    let buttons: Result<Vec<_>> = BUTTONS.iter().map(|(path, ..)| child(path)).collect();
    let frame = A11yNode {
        name: "wayai test-client".to_owned(),
        role: "frame".to_owned(),
        showing: true,
        children: buttons?,
    };
    server.at(FRAME, frame).await?;
    for (path, name, quadrant, showing) in BUTTONS {
        let node = A11yNode {
            name: name.to_owned(),
            role: "push button".to_owned(),
            showing,
            children: Vec::new(),
        };
        server.at(path, node).await?;
        let extents = A11yBox {
            size: Arc::clone(&size),
            quadrant,
        };
        server.at(path, extents).await?;
    }
    // Registering with the registry is what lists the app on the bus.
    let root_path = ObjectPath::try_from(ROOT)?;
    connection
        .call_method(
            Some("org.a11y.atspi.Registry"),
            ROOT,
            Some("org.a11y.atspi.Socket"),
            "Embed",
            &((bus.as_str(), root_path),),
        )
        .await
        .context("register with the accessibility registry")?;
    Ok(connection)
}
