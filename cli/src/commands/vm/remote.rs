use anyhow::{bail, Context, Result};
use base64::Engine;
use std::cell::OnceCell;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use super::host::{HostFacts, Preflight, VmStatus};
use super::key::{self, DiskKey};
use super::qemu::SHARE_TAG;
use super::state::validate_name;
use super::{Install, VmHost, VmSpec};
use crate::commands::restore::remote::INSTALLER_TEST;
use crate::utils::command::{nix_command, shell_quote, shell_words, stdout_checked};
use crate::utils::ssh::{self, Login};

pub const LOCAL: &str = "local";

#[derive(Clone, Debug)]
pub struct Runner {
    label: String,
    login: Option<Login>,
    neo: OnceCell<String>,
}

pub fn resolve(spec: &str) -> Result<Runner> {
    let spec = spec.trim();
    if spec.is_empty() {
        bail!("give the VM host: local, user@host[:port] or an ssh_config alias");
    }
    let spec = crate::commands::restore::vm::host_spec(spec)?;
    let spec = spec.as_str();
    Ok(Runner {
        label: spec.to_string(),
        login: (spec != LOCAL).then(|| Login::new(spec, None, false)),
        neo: OnceCell::new(),
    })
}

pub fn runtime_path() -> Result<String> {
    if let Some(p) = std::env::var("NEO_VM_RUNTIME")
        .ok()
        .filter(|p| !p.is_empty())
    {
        if !Path::new(&p).join("bin/qemu-system-x86_64").exists() {
            bail!("NEO_VM_RUNTIME={p} holds no qemu-system-x86_64");
        }
        return Ok(p);
    }
    if let Some(out) = std::env::var("NEO_VM_RUNTIME_OUT")
        .ok()
        .filter(|p| Path::new(p).exists())
    {
        return Ok(out);
    }
    if let Some(drv) = std::env::var("NEO_VM_RUNTIME_DRV")
        .ok()
        .filter(|p| Path::new(p).exists())
    {
        println!("Building the VM runtime (QEMU, OVMF, the installer) …");
        let out = stdout_checked(
            nix_command("nix")
                .args(["build", "--no-link", "--print-out-paths"])
                .arg(format!("{drv}^out")),
            "nix build neo-vm-runtime",
        )?;
        if let Some(p) = out.lines().map(str::trim).find(|l| !l.is_empty()) {
            return Ok(p.to_string());
        }
    }
    bail!("this neo does not know its VM runtime: build it with `nix build github:madebydamo/neo#neo-vm-runtime` and set NEO_VM_RUNTIME to the result")
}

fn free_local_port() -> Result<u16> {
    let l = TcpListener::bind("127.0.0.1:0").context("find a free local port")?;
    Ok(l.local_addr()?.port())
}

impl Runner {
    pub fn open(spec: &str) -> Result<Runner> {
        resolve(spec)
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn is_local(&self) -> bool {
        self.login.is_none()
    }

    pub fn login(&self) -> Option<&Login> {
        self.login.as_ref()
    }

    fn remote_neo(&self, login: &Login) -> Result<String> {
        if let Some(n) = self.neo.get() {
            return Ok(n.clone());
        }
        let probe = login
            .output(
                "uname -m; if command -v nix-store >/dev/null; then echo nix; else echo no-nix; fi",
            )
            .with_context(|| format!("log in to the VM host {}", self.label))?;
        let mut lines = probe.lines().map(str::trim);
        let arch = lines.next().unwrap_or("").to_string();
        if arch != "x86_64" {
            bail!(
                "{} is {arch}: restore VMs run on x86_64 hosts only",
                self.label
            );
        }
        if lines.next() != Some("nix") {
            bail!(
                "Nix is missing on {}: a VM host needs Nix (https://nixos.org/download)",
                self.label
            );
        }
        let neo = match std::env::var("NEO_PACKAGE")
            .ok()
            .filter(|p| p.starts_with("/nix/store/") && Path::new(p).exists())
        {
            Some(pkg) => {
                println!("Copying this neo to {} …", self.label);
                self.nix_copy(login, &pkg)?;
                format!("{pkg}/bin/neo")
            }
            None => "neo".to_string(),
        };
        let _ = self.neo.set(neo.clone());
        Ok(neo)
    }

    fn nix_copy(&self, login: &Login, path: &str) -> Result<()> {
        let status = nix_command("nix")
            .args(["copy", "--no-check-sigs", "--to"])
            .arg(format!("ssh-ng://{}", login.user_host))
            .arg(path)
            .env("NIX_SSHOPTS", login.opts().join(" "))
            .status()
            .context("run nix copy")?;
        if !status.success() {
            bail!(
                "nix copy to {} failed: the login user must be a Nix trusted user there (Neo hosts: homeserver is one)",
                self.label
            );
        }
        Ok(())
    }

    fn command(&self, args: &[&str]) -> Result<Command> {
        match &self.login {
            None => {
                let exe = match std::env::var_os("NEO_VM_HOST_NEO").filter(|v| !v.is_empty()) {
                    Some(v) => PathBuf::from(v),
                    None => std::env::current_exe().context("find this neo")?,
                };
                let mut c = Command::new(exe);
                c.arg("vm-host").args(args);
                Ok(c)
            }
            Some(login) => {
                let neo = self.remote_neo(login)?;
                Ok(login.ssh(&format!(
                    "{} vm-host {}",
                    shell_quote(&neo),
                    shell_words(args)
                )))
            }
        }
    }

    fn tty_command(&self, args: &[&str]) -> Result<Command> {
        match &self.login {
            None => self.command(args),
            Some(login) => {
                let neo = self.remote_neo(login)?;
                let mut c = Command::new("ssh");
                c.args(login.opts())
                    .arg("-t")
                    .arg(&login.user_host)
                    .arg(format!(
                        "{} vm-host {}",
                        shell_quote(&neo),
                        shell_words(args)
                    ));
                Ok(c)
            }
        }
    }

    fn output(&self, args: &[&str]) -> Result<Vec<u8>> {
        let out = self
            .command(args)?
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .with_context(|| format!("run neo vm-host on {}", self.label))?;
        if !out.status.success() {
            bail!(
                "neo vm-host {} on {} failed; its message is above",
                args.first().unwrap_or(&""),
                self.label
            );
        }
        Ok(out.stdout)
    }

    fn run(&self, args: &[&str]) -> Result<()> {
        let status = self
            .command(args)?
            .stdin(Stdio::null())
            .status()
            .with_context(|| format!("run neo vm-host on {}", self.label))?;
        if !status.success() {
            bail!(
                "neo vm-host {} on {} failed; its message is above",
                args.first().unwrap_or(&""),
                self.label
            );
        }
        Ok(())
    }

    pub fn preflight(&self, spec: &VmSpec) -> Result<HostFacts> {
        let json = serde_json::to_string(spec)?;
        let mut args = vec!["preflight", "--spec", json.as_str()];
        if !self.is_local() {
            args.push("--require-linger");
        }
        let report: Preflight = serde_json::from_slice(&self.output(&args)?)
            .context("parse the VM host's preflight")?;
        if !report.errors.is_empty() {
            bail!(
                "{} cannot run the VM:\n  - {}",
                self.label,
                report.errors.join("\n  - ")
            );
        }
        for w in &report.warnings {
            crate::say_warn!("{}: {w}", self.label);
        }
        Ok(report.facts)
    }

    pub fn create_install(&self, spec: &VmSpec, key: &DiskKey) -> Result<RunnerInstall> {
        validate_name(&spec.name)?;
        let runtime = runtime_path()?;
        if let Some(login) = &self.login {
            self.remote_neo(login)?;
            println!("Copying the VM runtime to {} …", self.label);
            self.nix_copy(login, &runtime)?;
        }
        let client_key = key::client_key_path(&self.label, &spec.name)?;
        if !client_key.exists() {
            key.save(&client_key, &spec.key_recipients)?;
        }
        let cipher =
            fs::read(&client_key).with_context(|| format!("read {}", client_key.display()))?;
        let started = self.spawn_hold(spec, key, &runtime, &cipher);
        let (hold, input, output, ssh_port) = match started {
            Ok(s) => s,
            Err(e) => {
                let _ = key::remove_client_key(&self.label, &spec.name);
                return Err(e);
            }
        };
        let mut install = RunnerInstall {
            host: self.clone(),
            name: spec.name.clone(),
            hold,
            input: Some(input),
            output,
            tunnel: None,
            login: Login::new(
                &format!("root@127.0.0.1:{ssh_port}"),
                spec.admin_key.as_deref(),
                true,
            ),
            share: spec.backup_dir.is_some(),
            key: DiskKey::parse(key.expose())?,
            ssh_port,
        };
        match install.connect(spec.admin_key.as_deref()) {
            Ok(()) => Ok(install),
            Err(e) => {
                Box::new(install).abort(false);
                Err(e)
            }
        }
    }

    fn spawn_hold(
        &self,
        spec: &VmSpec,
        key: &DiskKey,
        runtime: &str,
        cipher: &[u8],
    ) -> Result<(Child, ChildStdin, BufReader<ChildStdout>, u16)> {
        let json = serde_json::to_string(spec)?;
        let mut child = self
            .command(&["create", "--spec", &json, "--runtime", runtime])?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("run neo vm-host create on {}", self.label))?;
        let mut input = child.stdin.take().context("stdin of vm-host create")?;
        let mut output = BufReader::new(child.stdout.take().context("stdout of vm-host create")?);
        let b64 = base64::engine::general_purpose::STANDARD.encode(cipher);
        let sent = writeln!(input, "{}\n{b64}", key.expose()).and_then(|_| input.flush());
        let mut port = None;
        if sent.is_ok() {
            let mut line = String::new();
            while output.read_line(&mut line).unwrap_or(0) > 0 {
                if let Some(p) = line.trim().strip_prefix("READY ") {
                    port = p.parse::<u16>().ok();
                    break;
                }
                print!("{line}");
                line.clear();
            }
        }
        match port {
            Some(p) => Ok((child, input, output, p)),
            None => {
                drop(input);
                let _ = child.wait();
                bail!(
                    "the VM did not start on {}; the message is above",
                    self.label
                )
            }
        }
    }

    pub fn start(&self, name: &str, key: &DiskKey) -> Result<()> {
        let mut child = self
            .command(&["start", name])?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("run neo vm-host start on {}", self.label))?;
        if let Some(mut input) = child.stdin.take() {
            let _ = writeln!(input, "{}", key.expose());
        }
        let out = child.wait_with_output()?;
        if !out.status.success() || !String::from_utf8_lossy(&out.stdout).contains("STARTED") {
            bail!(
                "{name} did not start on {}; the message is above",
                self.label
            );
        }
        Ok(())
    }

    pub fn stop(&self, name: &str, now: bool) -> Result<()> {
        let mut args = vec!["stop", name];
        if now {
            args.push("--now");
        }
        self.run(&args)
    }

    pub fn rm(&self, name: &str) -> Result<()> {
        self.run(&["rm", name])
    }

    pub fn list(&self) -> Result<Vec<VmStatus>> {
        serde_json::from_slice(&self.output(&["list"])?).context("parse the VM list")
    }

    pub fn status(&self, name: &str) -> Result<VmStatus> {
        self.list()?
            .into_iter()
            .find(|v| v.meta.name == name)
            .with_context(|| format!("there is no VM named {name} on {}", self.label))
    }

    pub fn key_file(&self, name: &str) -> Result<Vec<u8>> {
        self.output(&["key", name])
    }

    pub fn console(&self, name: &str) -> Result<()> {
        let status = self.tty_command(&["console", name])?.status()?;
        if !status.success() {
            bail!("the console of {name} ended with {status}");
        }
        Ok(())
    }

    pub fn guest_ssh(
        &self,
        vm: &VmStatus,
        user: &str,
        known_hosts: Option<&Path>,
        argv: &[String],
    ) -> Command {
        let mut c = Command::new("ssh");
        c.args(["-p", &vm.meta.ssh_port.to_string()]);
        match known_hosts {
            Some(kh) => {
                c.arg("-o")
                    .arg(format!("UserKnownHostsFile={}", kh.display()))
                    .args(["-o", "StrictHostKeyChecking=yes"]);
            }
            None => {
                c.arg("-o")
                    .arg(format!(
                        "HostKeyAlias=neo-vm-{}-{}",
                        key::encode_label(&self.label),
                        vm.meta.name
                    ))
                    .args(["-o", "StrictHostKeyChecking=accept-new"]);
            }
        }
        if let Some(login) = &self.login {
            c.arg("-J").arg(login.spec());
        }
        c.arg(format!("{user}@127.0.0.1")).args(argv);
        c
    }
}

pub struct RunnerInstall {
    host: Runner,
    name: String,
    hold: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    tunnel: Option<Child>,
    login: Login,
    share: bool,
    key: DiskKey,
    ssh_port: u16,
}

impl VmHost for Runner {
    fn label(&self) -> &str {
        &self.label
    }

    fn preflight(&self, spec: &VmSpec) -> Result<HostFacts> {
        Runner::preflight(self, spec)
    }

    fn create(&self, spec: &VmSpec, key: &DiskKey) -> Result<Box<dyn Install>> {
        Ok(Box::new(self.create_install(spec, key)?))
    }
}

impl RunnerInstall {
    pub fn host(&self) -> &Runner {
        &self.host
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn host_ssh_port(&self) -> u16 {
        self.ssh_port
    }

    fn connect(&mut self, admin_key: Option<&Path>) -> Result<()> {
        if let Some(host_login) = self.host.login.clone() {
            let local = free_local_port()?;
            let mut c = Command::new("ssh");
            c.args(host_login.opts())
                .args(["-N", "-o", "ExitOnForwardFailure=yes", "-L"])
                .arg(format!("127.0.0.1:{local}:127.0.0.1:{}", self.ssh_port))
                .arg(&host_login.user_host)
                .stdin(Stdio::null());
            let mut tunnel = c.spawn().context("start the SSH tunnel to the VM host")?;
            let start = Instant::now();
            loop {
                if TcpStream::connect(("127.0.0.1", local)).is_ok() {
                    break;
                }
                if let Some(status) = tunnel.try_wait()? {
                    bail!("the SSH tunnel to {} ended ({status})", self.host.label);
                }
                if start.elapsed() > Duration::from_secs(30) {
                    let _ = tunnel.kill();
                    bail!("the SSH tunnel to {} did not open", self.host.label);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            self.tunnel = Some(tunnel);
            self.login = Login::new(&format!("root@127.0.0.1:{local}"), admin_key, true);
        }
        if admin_key.is_none() {
            return Ok(());
        }
        println!("Waiting for the installer in {} …", self.name);
        if !ssh::poll_until(Duration::from_secs(600), Duration::from_secs(5), || {
            self.hold_alive() && self.login.ok(INSTALLER_TEST)
        }) {
            bail!(
                "the installer in {} did not answer over SSH within 10 minutes; its console: neo vm console {} --on {}",
                self.name,
                self.name,
                self.host.label
            );
        }
        Ok(())
    }

    fn hold_alive(&mut self) -> bool {
        matches!(self.hold.try_wait(), Ok(None))
    }

    fn send(&mut self, lines: &str, expect: &[&str]) -> Option<String> {
        let input = self.input.as_mut()?;
        input.write_all(lines.as_bytes()).ok()?;
        input.flush().ok()?;
        let mut line = String::new();
        loop {
            line.clear();
            if self.output.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let t = line.trim();
            if expect.contains(&t) {
                return Some(t.to_string());
            }
            println!("{t}");
        }
    }

    pub fn client_key_path(&self) -> Result<PathBuf> {
        key::client_key_path(&self.host.label, &self.name)
    }
}

impl Install for RunnerInstall {
    fn login(&self) -> Login {
        self.login.clone()
    }

    fn share_tag(&self) -> Option<&str> {
        self.share.then_some(SHARE_TAG)
    }

    fn finish(&mut self) -> Result<()> {
        let msg = format!("finish\n{}\n", self.key.expose());
        match self.send(&msg, &["STARTED", "FAILED"]).as_deref() {
            Some("STARTED") => Ok(()),
            Some(_) => bail!(
                "{} did not start from its disk on {}; the message is above",
                self.name,
                self.host.label
            ),
            None => bail!(
                "lost the connection to {} while {} restarted from its disk: neo vm list --on {}",
                self.host.label,
                self.name,
                self.host.label
            ),
        }
    }

    fn abort(mut self: Box<Self>, keep: bool) {
        let cmd = if keep { "abort keep\n" } else { "abort\n" };
        if self.send(cmd, &["ABORTED"]).is_none() {
            let _ = self.input.take();
            let _ = self.hold.wait();
            let r = if keep {
                self.host.stop(&self.name, true)
            } else {
                self.host.rm(&self.name)
            };
            if let Err(e) = r {
                crate::say_warn_err!("cleaning up {} on {}: {e:#}", self.name, self.host.label);
            }
        }
        if !keep {
            if let Err(e) = key::remove_client_key(&self.host.label, &self.name) {
                crate::say_warn_err!("{e:#}");
            }
        }
    }
}

impl Drop for RunnerInstall {
    fn drop(&mut self) {
        if let Some(mut t) = self.tunnel.take() {
            let _ = t.kill();
            let _ = t.wait();
        }
        let _ = self.input.take();
        let ended = ssh::poll_until(Duration::from_secs(20), Duration::from_millis(200), || {
            !matches!(self.hold.try_wait(), Ok(None))
        });
        if !ended {
            let _ = self.hold.kill();
            let _ = self.hold.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::vm::{image, qemu::Runtime, state::Paths, Phase};
    use crate::utils::fsutil::{random_hex, TempDir};

    fn id_kept(tmp: &TempDir) -> String {
        tmp.join("id_ed25519").display().to_string()
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    #[ignore = "starts a QEMU VM: needs /dev/kvm, age, NEO_VM_RUNTIME and NEO_VM_HOST_NEO (target/debug/neo)"]
    fn live_local_vm_runs_from_an_encrypted_disk() {
        let tmp = TempDir::new("neo-vm-live").unwrap();
        let on = std::env::var("NEO_VM_TEST_HOST").unwrap_or_else(|_| LOCAL.to_string());
        let state = std::env::var_os("NEO_VM_TEST_STATE")
            .map(PathBuf::from)
            .unwrap_or_else(|| tmp.join("state"));
        std::env::set_var("NEO_VM_STATE_DIR", &state);
        std::env::set_var("XDG_CONFIG_HOME", tmp.join("config"));
        let id = tmp.join("id_ed25519");
        assert!(Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&id)
            .status()
            .unwrap()
            .success());
        let public = key::admin_public_key(&id).unwrap();
        let name = "c1live";
        let spec = VmSpec {
            name: name.into(),
            machine: "c1live".into(),
            memory: 2048 << 20,
            cores: 2,
            disk_size: 8 << 30,
            admin_public_key: public.clone(),
            admin_key: Some(id.clone()),
            key_recipients: vec![public],
            ..VmSpec::default()
        };
        let host = Runner::open(&on).unwrap();
        match host.preflight(&spec) {
            Ok(facts) => assert!(facts.ssh_port >= 22220),
            Err(e) => {
                let msg = format!("{e:#}");
                assert!(
                    !host.is_local()
                        && msg.matches("\n  - ").count() == 1
                        && msg.contains("lingering is off"),
                    "{msg}"
                );
            }
        }
        let disk_key = DiskKey::new().unwrap();
        let mut install = VmHost::create(&host, &spec, &disk_key).unwrap();
        let paths = Paths::new(name).unwrap();
        assert!(!paths.key().exists(), "disk.key stays after QEMU runs");
        assert!(paths.key_age().exists());
        assert!(key::client_key_path(&on, name).unwrap().exists());

        let marker = random_hex(24).unwrap();
        let login = install.login();
        let echoed = login
            .output(&format!(
                "printf %s {marker} | dd of=/dev/disk/by-id/virtio-neo-main bs=1M seek=100 conv=fsync status=none && dd if=/dev/disk/by-id/virtio-neo-main bs=1M skip=100 count=1 status=none | head -c 48"
            ))
            .unwrap();
        assert_eq!(echoed, marker);
        let _ = login.ok("systemctl reboot");
        install.finish().unwrap();
        drop(install);

        let vm = host.status(name).unwrap();
        assert_eq!(vm.meta.phase, Phase::Installed);
        assert!(vm.running());
        host.stop(name, true).unwrap();
        assert!(!host.status(name).unwrap().running());

        let rt = Runtime::new(&vm.meta.runtime).unwrap();
        assert!(image::is_encrypted(
            &image::info(&rt, &paths.disk()).unwrap()
        ));
        let raw = std::fs::read(paths.disk()).unwrap();
        assert!(
            !contains(&raw, marker.as_bytes()),
            "the marker is readable in the image"
        );
        assert!(!contains(&raw, b"BEGIN OPENSSH PRIVATE KEY"));
        assert!(!contains(&raw, disk_key.expose().as_bytes()));

        let again = DiskKey::decrypt(&host.key_file(name).unwrap(), &[id]).unwrap();
        assert_eq!(again.expose(), disk_key.expose());
        host.start(name, &again).unwrap();
        assert!(host.status(name).unwrap().running());
        assert!(!paths.key().exists());
        if std::env::var_os("NEO_VM_TEST_KEEP").is_some() {
            println!("kept: {} {}", tmp.path().display(), id_kept(&tmp));
            std::mem::forget(tmp);
            return;
        }
        host.rm(name).unwrap();
        key::remove_client_key(&on, name).unwrap();
        assert!(!paths.state.exists() && !paths.run.exists());
    }
}
