use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use crate::FindError;

/// Where distributions keep the accessibility bus's D-Bus configuration.
const CONFIG: [&str; 2] = [
    "/usr/share/defaults/at-spi2/accessibility.conf",
    "/usr/share/at-spi2/accessibility.conf",
];
/// Where distributions keep the AT-SPI registry daemon.
const REGISTRYD: [&str; 4] = [
    "/usr/lib/at-spi2-registryd",
    "/usr/libexec/at-spi2-registryd",
    "/usr/lib/at-spi2-core/at-spi2-registryd",
    "/usr/lib/x86_64-linux-gnu/at-spi2-core/at-spi2-registryd",
];

/// A private AT-SPI accessibility bus for the apps wayai launches: a `dbus-daemon` with the
/// accessibility configuration plus the registry that lists the apps on it. Apps find it
/// through `AT_SPI_BUS_ADDRESS`; the desktop's own bus is never touched. Both processes
/// stop when this is dropped.
#[derive(Debug)]
pub struct A11yBus {
    address: String,
    daemon: Child,
    registry: Child,
}

impl A11yBus {
    /// Starts the bus and its registry.
    ///
    /// # Errors
    /// at-spi2-core or `dbus-daemon` is missing, or the daemon does not report an address.
    pub fn start() -> Result<Self, FindError> {
        let config = first_existing(&CONFIG).ok_or_else(|| missing("its D-Bus configuration"))?;
        let registryd = first_existing(&REGISTRYD).ok_or_else(|| missing("at-spi2-registryd"))?;
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={config}"))
            .args(["--nofork", "--print-address"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| FindError::BusStart(format!("dbus-daemon: {err}")))?;
        let address = match read_address(&mut daemon) {
            Ok(address) => address,
            Err(err) => {
                stop(&mut daemon);
                return Err(err);
            }
        };
        let registry = Command::new(registryd)
            .env("AT_SPI_BUS_ADDRESS", &address)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let registry = match registry {
            Ok(registry) => registry,
            Err(err) => {
                stop(&mut daemon);
                return Err(FindError::BusStart(format!("{registryd}: {err}")));
            }
        };
        Ok(Self {
            address,
            daemon,
            registry,
        })
    }

    /// The bus address, for `AT_SPI_BUS_ADDRESS`.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// What launched apps need to put their accessibility trees on this bus. Qt only
    /// publishes its tree when told to.
    #[must_use]
    pub fn app_env(&self) -> Vec<(String, String)> {
        vec![
            ("AT_SPI_BUS_ADDRESS".to_owned(), self.address.clone()),
            (
                "QT_LINUX_ACCESSIBILITY_ALWAYS_ON".to_owned(),
                "1".to_owned(),
            ),
            ("QT_ACCESSIBILITY".to_owned(), "1".to_owned()),
        ]
    }
}

impl Drop for A11yBus {
    fn drop(&mut self) {
        stop(&mut self.registry);
        stop(&mut self.daemon);
    }
}

fn first_existing<'a>(candidates: &[&'a str]) -> Option<&'a str> {
    candidates
        .iter()
        .copied()
        .find(|path| Path::new(path).exists())
}

fn missing(what: &str) -> FindError {
    FindError::BusStart(format!("{what} not found; install at-spi2-core"))
}

fn read_address(daemon: &mut Child) -> Result<String, FindError> {
    let stdout = daemon
        .stdout
        .take()
        .ok_or_else(|| FindError::BusStart("dbus-daemon has no stdout".to_owned()))?;
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .map_err(|err| FindError::BusStart(format!("dbus-daemon: {err}")))?;
    let address = line.trim().to_owned();
    if address.is_empty() {
        return Err(FindError::BusStart(
            "dbus-daemon exited without an address".to_owned(),
        ));
    }
    Ok(address)
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
