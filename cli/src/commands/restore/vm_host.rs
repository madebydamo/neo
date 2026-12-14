use anyhow::Result;

use crate::cluster::config::ClientConfig;

pub use crate::commands::vm::{
    client_key_path, client_lock, open, DiskKey, HostFacts, Install, PortForward, VmHost, VmSpec,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Machine {
    pub ssh: Vec<String>,
    pub repo: Option<String>,
    pub store: Option<String>,
    pub vm_host: bool,
}

pub fn machine(name: &str) -> Result<Option<Machine>> {
    if name == "local" || name.contains('@') || name.contains(':') {
        return Ok(None);
    }
    let cfg = ClientConfig::load()?;
    if !cfg.exists {
        return Ok(None);
    }
    Ok(cfg.find(name, None).ok().map(|r| Machine {
        ssh: r.machine.ssh.clone(),
        repo: r.machine.repo.clone(),
        store: r.machine.store.clone(),
        vm_host: r.machine.vm_host,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_parse() {
        let f: PortForward = "8443:443".parse().unwrap();
        assert_eq!(f.to_string(), "8443:443");
        assert!("x".parse::<PortForward>().is_err());
    }

    #[test]
    fn logins_are_no_machines() {
        assert_eq!(machine("local").unwrap(), None);
        assert_eq!(machine("root@10.0.0.1").unwrap(), None);
    }
}
