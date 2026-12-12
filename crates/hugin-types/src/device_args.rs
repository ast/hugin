use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Selects a receiver: a driver name plus driver-specific key/value arguments
/// (for example `serial`, or `path` for the file player).
///
/// Written as `driver` or `driver,key=value,key=value`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DeviceArgs {
    pub driver: String,
    pub args: Vec<(String, String)>,
}

impl DeviceArgs {
    pub fn new(driver: impl Into<String>) -> Self {
        DeviceArgs {
            driver: driver.into(),
            args: Vec::new(),
        }
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.args.push((key.into(), value.into()));
        self
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

impl FromStr for DeviceArgs {
    type Err = String;

    fn from_str(s: &str) -> Result<DeviceArgs, String> {
        let mut parts = s.split(',');
        let driver = parts.next().unwrap_or_default().trim();
        if driver.is_empty() || driver.contains('=') {
            return Err(format!("'{s}' does not start with a driver name"));
        }
        let mut args = DeviceArgs::new(driver);
        for part in parts {
            let (key, value) = part
                .split_once('=')
                .ok_or_else(|| format!("device argument '{part}' is not key=value"))?;
            if key.trim().is_empty() {
                return Err(format!("device argument '{part}' has no key"));
            }
            args = args.with(key.trim(), value.trim());
        }
        Ok(args)
    }
}

impl fmt::Display for DeviceArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.driver)?;
        for (key, value) in &self.args {
            write!(f, ",{key}={value}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display() {
        let args: DeviceArgs = "sim, rate=192000,center=7.1e6".parse().unwrap();
        assert_eq!(args.driver, "sim");
        assert_eq!(args.get("rate"), Some("192000"));
        assert_eq!(args.get("center"), Some("7.1e6"));
        assert_eq!(args.get("serial"), None);
        assert_eq!(args.to_string(), "sim,rate=192000,center=7.1e6");

        assert_eq!(
            "airspyhf".parse::<DeviceArgs>().unwrap(),
            DeviceArgs::new("airspyhf")
        );
        assert!("".parse::<DeviceArgs>().is_err());
        assert!("rate=1".parse::<DeviceArgs>().is_err());
        assert!("sim,fast".parse::<DeviceArgs>().is_err());
        assert!("sim,=1".parse::<DeviceArgs>().is_err());
    }
}
