//! Port specifications and entry filters.

use crate::model::{Entry, Proto, Scope};
use std::ops::RangeInclusive;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
#[error("invalid port '{0}' (use 8080, 3000-3999 or a comma list)")]
pub struct PortSpecError(pub String);

/// A set of ports: single ports and inclusive ranges, e.g. `22,80,3000-3999`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PortSpec(pub Vec<RangeInclusive<u16>>);

impl FromStr for PortSpec {
    type Err = PortSpecError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || PortSpecError(s.to_string());
        let mut ranges = Vec::new();
        for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let range = match part.split_once('-') {
                Some((a, b)) => {
                    let a: u16 = a.trim().parse().map_err(|_| err())?;
                    let b: u16 = b.trim().parse().map_err(|_| err())?;
                    if a > b {
                        return Err(err());
                    }
                    a..=b
                }
                None => {
                    let p: u16 = part.parse().map_err(|_| err())?;
                    p..=p
                }
            };
            ranges.push(range);
        }
        if ranges.is_empty() {
            return Err(err());
        }
        Ok(PortSpec(ranges))
    }
}

impl PortSpec {
    pub fn contains(&self, port: u16) -> bool {
        self.0.iter().any(|r| r.contains(&port))
    }
}

/// All filters from the command line; empty fields match everything.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub protos: Vec<Proto>,
    pub ports: Vec<PortSpec>,
    pub process: Option<String>,
    pub pids: Vec<u32>,
    pub public_only: bool,
    pub local_only: bool,
    pub ipv4_only: bool,
    pub ipv6_only: bool,
}

impl Filter {
    pub fn matches(&self, e: &Entry) -> bool {
        (self.protos.is_empty() || self.protos.contains(&e.proto))
            && (self.ports.is_empty() || self.ports.iter().any(|p| p.contains(e.port)))
            && self
                .process
                .as_ref()
                .is_none_or(|p| e.process.to_lowercase().contains(&p.to_lowercase()))
            && (self.pids.is_empty() || self.pids.contains(&e.pid))
            && (!self.public_only || e.scope() != Scope::Local)
            && (!self.local_only || e.scope() == Scope::Local)
            && (!self.ipv4_only || e.address.is_ipv4())
            && (!self.ipv6_only || e.address.is_ipv6())
    }

    pub fn apply(&self, entries: Vec<Entry>) -> Vec<Entry> {
        entries.into_iter().filter(|e| self.matches(e)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::entry;

    #[test]
    fn parses_port_specs() {
        let spec: PortSpec = "22, 80,3000-3999".parse().unwrap();
        assert!(spec.contains(22) && spec.contains(80) && spec.contains(3500));
        assert!(!spec.contains(4000));
        assert!("".parse::<PortSpec>().is_err());
        assert!("70000".parse::<PortSpec>().is_err());
        assert!("90-80".parse::<PortSpec>().is_err());
        assert!("http".parse::<PortSpec>().is_err());
    }

    fn sample() -> Vec<Entry> {
        vec![
            entry(Proto::Tcp, "0.0.0.0", 80, 10, "nginx"),
            entry(Proto::Tcp, "127.0.0.1", 5432, 20, "postgres"),
            entry(Proto::Udp, "::", 5353, 30, "mDNSResponder"),
            entry(Proto::Tcp, "::1", 3000, 40, "node"),
        ]
    }

    fn names(f: &Filter) -> Vec<String> {
        f.apply(sample()).into_iter().map(|e| e.process).collect()
    }

    #[test]
    fn filters() {
        let f = Filter {
            protos: vec![Proto::Udp],
            ..Default::default()
        };
        assert_eq!(names(&f), ["mDNSResponder"]);
        let f = Filter {
            ports: vec!["1-1024".parse().unwrap(), "3000".parse().unwrap()],
            ..Default::default()
        };
        assert_eq!(names(&f), ["nginx", "node"]);
        let f = Filter {
            process: Some("POST".into()),
            ..Default::default()
        };
        assert_eq!(names(&f), ["postgres"]);
        let f = Filter {
            public_only: true,
            ..Default::default()
        };
        assert_eq!(names(&f), ["nginx", "mDNSResponder"]);
        let f = Filter {
            local_only: true,
            ipv6_only: true,
            ..Default::default()
        };
        assert_eq!(names(&f), ["node"]);
        let f = Filter {
            pids: vec![10, 20],
            ipv4_only: true,
            ..Default::default()
        };
        assert_eq!(names(&f), ["nginx", "postgres"]);
    }
}
