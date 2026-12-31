//! What a machine measured of itself, in the words that both ends of the connection share.
use serde::{Deserialize, Serialize};

/// The operation, and what a node announces when it can answer it.
pub const CAPABILITY: &str = "usage";

/// Every datum is optional: what could not be read is absent, never zero.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Usage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u64>,
    /// Of all its processors together, from 0 to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_mib: Option<u64>,
    /// What a new program could still take, not what nobody ever touched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_free_mib: Option<u64>,
    /// The volume where the account keeps its work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_mib: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_free_mib: Option<u64>,
    /// How long the machine has been on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub up_ms: Option<u64>,
    /// When it stops by itself, if it has that timer on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stops_ms: Option<u64>,
}

impl Usage {
    /// Without the data that contradict each other, which nobody should read as a measurement.
    pub fn checked(mut self) -> Self {
        let fits = |free: Option<u64>, whole: Option<u64>| free.filter(|free| whole.is_some_and(|whole| *free <= whole));
        self.cpus = self.cpus.filter(|n| *n > 0);
        self.cpu_percent = self.cpu_percent.filter(|n| *n <= 100);
        self.memory_mib = self.memory_mib.filter(|n| *n > 0);
        self.disk_mib = self.disk_mib.filter(|n| *n > 0);
        self.memory_free_mib = fits(self.memory_free_mib, self.memory_mib);
        self.disk_free_mib = fits(self.disk_free_mib, self.disk_mib);
        self
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn what_was_not_read_is_absent_and_comes_back_as_unknown() {
        let some = Usage { cpus: Some(8), memory_mib: Some(32_099), ..Usage::default() };
        assert_eq!(serde_json::to_string(&some).unwrap(), r#"{"cpus":8,"memory_mib":32099}"#);
        let read: Usage = serde_json::from_str(r#"{"machine":"nube","cpus":8,"memory_mib":32099,"later":true}"#).unwrap();
        assert_eq!(read, some);
    }

    #[test]
    fn a_measurement_that_contradicts_itself_is_unknown() {
        let odd = Usage { cpus: Some(0), cpu_percent: Some(101), memory_mib: Some(10), memory_free_mib: Some(11),
            disk_free_mib: Some(5), ..Usage::default() };
        assert_eq!(odd.checked(), Usage { memory_mib: Some(10), ..Usage::default() });
        let idle = Usage { cpu_percent: Some(0), disk_mib: Some(9), disk_free_mib: Some(0), ..Usage::default() };
        assert_eq!(idle.clone().checked(), idle, "a real zero stays");
    }
}
