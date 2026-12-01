//! Accelerometer access via `iio-sensor-proxy` (system D-Bus, `net.hadess.SensorProxy`): claims the
//! accelerometer and follows `AccelerometerOrientation` changes.
//!
//! A dedicated thread pushes each orientation into a channel; the process stays blocked (0 % CPU) while
//! the accelerometer does not move.

use std::fmt;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use zbus::blocking::Connection;

#[zbus::proxy(
    interface = "net.hadess.SensorProxy",
    default_service = "net.hadess.SensorProxy",
    default_path = "/net/hadess/SensorProxy",
    gen_async = false,
    gen_blocking = true
)]
trait Accelerometer {
    fn claim_accelerometer(&self) -> zbus::Result<()>;
    fn release_accelerometer(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn has_accelerometer(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn accelerometer_orientation(&self) -> zbus::Result<String>;
}

#[derive(Debug)]
pub enum Error {
    /// The system bus or the `iio-sensor-proxy` service is unreachable.
    Unavailable(zbus::Error),
    /// `iio-sensor-proxy` explicitly reports the absence of an accelerometer.
    NoAccelerometer,
    /// `ClaimAccelerometer` failed.
    Claim(zbus::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unavailable(e) => write!(f, "iio-sensor-proxy inaccessible : {e}"),
            Error::NoAccelerometer => {
                write!(f, "no accelerometer reported by iio-sensor-proxy")
            }
            Error::Claim(e) => write!(f, "ClaimAccelerometer : {e}"),
        }
    }
}

impl std::error::Error for Error {}

pub struct Sensor {
    proxy: AccelerometerProxy<'static>,
}

impl Sensor {
    pub fn claim() -> Result<Sensor, Error> {
        let conn = Connection::system().map_err(Error::Unavailable)?;
        let proxy = AccelerometerProxy::new(&conn).map_err(Error::Unavailable)?;

        // Error only if the property exists AND is false (a read error = property absent => continue).
        if let Ok(false) = proxy.has_accelerometer() {
            return Err(Error::NoAccelerometer);
        }

        proxy.claim_accelerometer().map_err(Error::Claim)?;
        Ok(Sensor { proxy })
    }

    /// Starts following `PropertiesChanged`, then, once the stream is armed, sends the current orientation
    /// (no race window between read and subscription). Each new orientation is then pushed into `tx`;
    /// the thread stops when the receiver is closed.
    pub fn watch(self, tx: Sender<String>) -> JoinHandle<()> {
        std::thread::spawn(move || {
            let mut changes = self.proxy.receive_accelerometer_orientation_changed();
            let initial = self
                .proxy
                .accelerometer_orientation()
                .unwrap_or_else(|_| "undefined".to_string());
            if tx.send(initial).is_err() {
                return;
            }
            for change in changes.by_ref() {
                let value = match change.get() {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if tx.send(value).is_err() {
                    break;
                }
            }
        })
    }
}

impl Drop for Sensor {
    fn drop(&mut self) {
        // Best-effort: releases the claim on shutdown.
        let _ = self.proxy.release_accelerometer();
    }
}
