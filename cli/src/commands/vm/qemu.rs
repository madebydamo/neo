use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::state::{Paths, VmMeta};

#[derive(Clone, Debug)]
pub struct Runtime(PathBuf);

impl Runtime {
    pub fn new(path: &str) -> Result<Runtime> {
        let rt = Runtime(PathBuf::from(path));
        if !rt.qemu().exists() {
            bail!("the VM runtime {path} is missing on this host (no qemu-system-x86_64 in it)");
        }
        Ok(rt)
    }

    pub fn qemu(&self) -> PathBuf {
        self.0.join("bin/qemu-system-x86_64")
    }

    pub fn qemu_img(&self) -> PathBuf {
        self.0.join("bin/qemu-img")
    }

    pub fn socat(&self) -> PathBuf {
        self.0.join("bin/socat")
    }

    pub fn ovmf_code(&self) -> PathBuf {
        self.0.join("share/ovmf/OVMF_CODE.fd")
    }

    pub fn ovmf_vars(&self) -> PathBuf {
        self.0.join("share/ovmf/OVMF_VARS.fd")
    }

    pub fn kernel(&self) -> PathBuf {
        self.0.join("installer/kernel")
    }

    pub fn initrd(&self) -> PathBuf {
        self.0.join("installer/initrd")
    }

    pub fn cmdline(&self) -> Result<String> {
        let p = self.0.join("installer/cmdline");
        Ok(std::fs::read_to_string(&p)
            .with_context(|| format!("read {}", p.display()))?
            .trim()
            .to_string())
    }
}

pub const SHARE_TAG: &str = "neobackup";

pub enum Boot<'a> {
    Installer {
        cmdline: String,
        admin_public_key: &'a str,
        backup_dir: Option<&'a str>,
    },
    Disk,
}

pub fn escape(value: &str) -> String {
    value.replace(',', ",,")
}

pub fn unit_name(name: &str) -> String {
    format!("neo-vm-{name}")
}

pub fn argv(rt: &Runtime, meta: &VmMeta, paths: &Paths, boot: &Boot) -> Vec<String> {
    let p = |path: PathBuf| escape(&path.to_string_lossy());
    let mut net = format!("user,id=n0,hostfwd=tcp:127.0.0.1:{}-:22", meta.ssh_port);
    for f in &meta.forwards {
        net.push_str(&format!(",hostfwd=tcp:127.0.0.1:{}-:{}", f.host, f.guest));
    }
    let mut a: Vec<String> = vec![
        rt.qemu().to_string_lossy().into_owned(),
        "-name".into(),
        format!("neo-vm-{},process=neo-vm-{}", meta.name, meta.name),
        "-nodefaults".into(),
        "-no-user-config".into(),
        "-display".into(),
        "none".into(),
        "-machine".into(),
        "q35,accel=kvm".into(),
        "-cpu".into(),
        "host".into(),
        "-m".into(),
        meta.memory_mib.to_string(),
        "-smp".into(),
        meta.cores.to_string(),
        "-drive".into(),
        format!(
            "if=pflash,format=raw,unit=0,readonly=on,file={}",
            p(rt.ovmf_code())
        ),
        "-drive".into(),
        format!("if=pflash,format=raw,unit=1,file={}", p(paths.efi_vars())),
        "-object".into(),
        format!("secret,id=k0,file={},format=raw", p(paths.key())),
        "-blockdev".into(),
        format!(
            "driver=file,node-name=main-file,filename={},discard=unmap",
            p(paths.disk())
        ),
        "-blockdev".into(),
        "driver=qcow2,node-name=main,file=main-file,encrypt.format=luks,encrypt.key-secret=k0,discard=unmap".into(),
        "-device".into(),
        "virtio-blk-pci,drive=main,serial=neo-main,bootindex=1".into(),
        "-netdev".into(),
        net,
        "-device".into(),
        "virtio-net-pci,netdev=n0".into(),
        "-device".into(),
        "virtio-rng-pci".into(),
        "-chardev".into(),
        format!(
            "socket,id=serial0,path={},server=on,wait=off,logfile={},logappend=on",
            p(paths.console()),
            p(paths.console_log())
        ),
        "-serial".into(),
        "chardev:serial0".into(),
        "-qmp".into(),
        format!("unix:{},server=on,wait=off", p(paths.qmp())),
    ];
    if let Boot::Installer {
        cmdline,
        admin_public_key,
        backup_dir,
    } = boot
    {
        a.extend([
            "-kernel".into(),
            rt.kernel().to_string_lossy().into_owned(),
            "-initrd".into(),
            rt.initrd().to_string_lossy().into_owned(),
            "-append".into(),
            cmdline.clone(),
            "-no-reboot".into(),
            "-fw_cfg".into(),
            format!(
                "name=opt/neo/authorized_keys,string={}",
                escape(admin_public_key)
            ),
        ]);
        if let Some(dir) = backup_dir {
            a.extend([
                "-virtfs".into(),
                format!(
                    "local,path={},mount_tag={SHARE_TAG},security_model=none,readonly=on",
                    escape(dir)
                ),
            ]);
        }
    }
    a
}

pub fn systemd_run(argv: &[String], meta: &VmMeta, paths: &Paths) -> Command {
    let mut c = super::host::user_systemd("systemd-run");
    c.args([
        "--user".to_string(),
        format!("--unit={}", unit_name(&meta.name)),
        "--collect".to_string(),
        "--quiet".to_string(),
        format!("--description=Neo VM {}", meta.name),
        "-p".to_string(),
        "KillMode=mixed".to_string(),
        "-p".to_string(),
        "TimeoutStopSec=30".to_string(),
        "-p".to_string(),
        format!("StandardOutput=append:{}", paths.qemu_log().display()),
        "-p".to_string(),
        format!("StandardError=append:{}", paths.qemu_log().display()),
        "--".to_string(),
    ])
    .args(argv);
    c
}

pub struct Qmp {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Qmp {
    pub fn connect(path: &Path) -> Result<Qmp> {
        let s = UnixStream::connect(path).with_context(|| format!("connect {}", path.display()))?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        let writer = s.try_clone()?;
        let mut q = Qmp {
            reader: BufReader::new(s),
            writer,
        };
        let greeting = q.read()?;
        if greeting.get("QMP").is_none() {
            bail!("{} is not a QMP monitor", path.display());
        }
        q.execute("qmp_capabilities")?;
        Ok(q)
    }

    fn read(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            bail!("QEMU closed its monitor");
        }
        serde_json::from_str(&line).context("parse a QMP message")
    }

    pub fn execute(&mut self, command: &str) -> Result<Value> {
        let msg = json!({ "execute": command });
        self.writer.write_all(format!("{msg}\n").as_bytes())?;
        loop {
            let v = self.read()?;
            if v.get("event").is_some() {
                continue;
            }
            if let Some(e) = v.get("error") {
                bail!(
                    "QEMU refused {command}: {}",
                    e["desc"].as_str().unwrap_or("error")
                );
            }
            if let Some(r) = v.get("return") {
                return Ok(r.clone());
            }
        }
    }

    pub fn status(&mut self) -> Result<String> {
        Ok(self.execute("query-status")?["status"]
            .as_str()
            .unwrap_or("unknown")
            .to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::vm::state::{Phase, PortForward};

    fn fixture() -> (Runtime, VmMeta, Paths) {
        let meta = VmMeta {
            name: "devcopy".into(),
            machine: "dev".into(),
            phase: Phase::Installing,
            memory_mib: 4096,
            cores: 2,
            disk_size: 64 << 30,
            ssh_port: 22220,
            forwards: vec![PortForward {
                host: 8443,
                guest: 443,
            }],
            runtime: "/nix/store/rt".into(),
            original: None,
            host_key: None,
            created: 0,
        };
        let paths = Paths {
            state: PathBuf::from("/state/devcopy"),
            run: PathBuf::from("/run/user/1000/neo-vm/devcopy"),
            name: "devcopy".into(),
        };
        (Runtime(PathBuf::from("/nix/store/rt")), meta, paths)
    }

    #[test]
    fn argv_never_contains_the_key() {
        let (rt, meta, paths) = fixture();
        let key = crate::commands::vm::key::DiskKey::new().unwrap();
        let boot = Boot::Installer {
            cmdline: "init=/x console=ttyS0".into(),
            admin_public_key: "ssh-ed25519 AAAA",
            backup_dir: Some("/backups/a,b"),
        };
        for b in [boot, Boot::Disk] {
            let a = argv(&rt, &meta, &paths, &b);
            let run = systemd_run(&a, &meta, &paths);
            let all = crate::utils::command::argv(&run).join(" ");
            assert!(!all.contains(key.expose()));
            assert!(
                all.contains("secret,id=k0,file=/run/user/1000/neo-vm/devcopy/disk.key,format=raw")
            );
            assert!(all.contains("encrypt.key-secret=k0"));
            assert!(all.contains("hostfwd=tcp:127.0.0.1:22220-:22,hostfwd=tcp:127.0.0.1:8443-:443"));
            assert!(!run
                .get_envs()
                .any(|(_, v)| v.is_some_and(|v| v.to_string_lossy().contains(key.expose()))));
        }
    }

    #[test]
    fn installer_mode_adds_kernel_key_and_share() {
        let (rt, meta, paths) = fixture();
        let a = argv(
            &rt,
            &meta,
            &paths,
            &Boot::Installer {
                cmdline: "init=/x".into(),
                admin_public_key: "ssh-ed25519 AAAA",
                backup_dir: Some("/backups/a,b"),
            },
        );
        assert!(a.contains(&"-no-reboot".to_string()));
        assert!(a.contains(&"name=opt/neo/authorized_keys,string=ssh-ed25519 AAAA".to_string()));
        assert!(a.contains(
            &"local,path=/backups/a,,b,mount_tag=neobackup,security_model=none,readonly=on"
                .to_string()
        ));
        let disk = argv(&rt, &meta, &paths, &Boot::Disk);
        assert!(!disk
            .iter()
            .any(|x| x == "-kernel" || x == "-no-reboot" || x == "-virtfs"));
    }
}
