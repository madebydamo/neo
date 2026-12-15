pub use crate::commands::vm::{
    client_key_path, client_lock, open, DiskKey, HostFacts, Install, PortForward, VmHost, VmSpec,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_parse() {
        let f: PortForward = "8443:443".parse().unwrap();
        assert_eq!(f.to_string(), "8443:443");
        assert!("x".parse::<PortForward>().is_err());
    }
}
