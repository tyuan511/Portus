use std::time::{Duration, Instant};
use crate::settings::HostProtocol;
use super::*;
use crate::settings::{HostIcon, HostKeyPolicy};
use gpui_terminal::{Terminal, TerminalBuilder};
use russh::client::Handler as _;
use russh::keys::PublicKeyOrCertificate;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

#[test]
fn telemetry_waits_for_visibility_and_resumes_after_an_idle_interval() {
    runtime().block_on(async {
        let (visibility, mut active) = watch::channel(false);
        let mut cadence = tokio::time::interval(Duration::from_millis(10));
        cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let pause = Duration::from_millis(30);
        let resume = Duration::from_secs(2);

        // Hidden at startup, and again after a successful foreground probe.
        for _ in 0..2 {
            assert!(
                tokio::time::timeout(pause, next_telemetry_probe(&mut active, &mut cadence))
                    .await
                    .is_err()
            );
            visibility.send_replace(true);
            assert!(
                tokio::time::timeout(resume, next_telemetry_probe(&mut active, &mut cadence))
                    .await
                    .unwrap()
            );
            visibility.send_replace(false);
        }

        // The last published value can still be true when the terminal closes.
        visibility.send_replace(true);
        drop(visibility);
        assert!(!next_telemetry_probe(&mut active, &mut cadence).await);
    });
}

#[test]
fn command_queue_coalesces_input_and_keeps_latest_resize() {
    let queue = CommandQueue::new();
    assert!(queue.push_data(b"printf "));
    assert!(queue.push_data(b"ready\n"));
    queue.push_resize(GridSize {
        columns: 80,
        rows: 24,
    });
    queue.push_resize(GridSize {
        columns: 120,
        rows: 40,
    });

    assert!(matches!(
        runtime().block_on(queue.recv()),
        Some(SshCommand::Data(bytes)) if bytes == b"printf ready\n"
    ));
    assert!(matches!(
        runtime().block_on(queue.recv()),
        Some(SshCommand::Resize(GridSize { columns: 120, rows: 40 }))
    ));
}

#[test]
fn host_key_policy_governs_unknown_server_keys() {
    // Server keys arrive without a comment from key exchange.
    const TEST_KEY: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHgqcSlAjpgJ0RmCFyD/WtgJ+nZtgtYURS0MqCuNs3Ku";
    let public = russh::keys::PublicKey::from_openssh(TEST_KEY).unwrap();
    let server_key = PublicKeyOrCertificate::PublicKey {
        key: public.clone(),
        hash_alg: None,
    };

    fn handler(
        policy: HostKeyPolicy,
        known_hosts: &std::path::Path,
        events: async_channel::Sender<SshUiEvent>,
    ) -> ClientHandler {
        ClientHandler {
            host: "portus-policy.test".into(),
            port: 2222,
            events,
            key_error: Arc::new(Mutex::new(None)),
            host_key_policy: policy,
            known_hosts: Some(known_hosts.to_path_buf()),
            forwarded_tx: None,
            forward_agent: false,
        }
    }

    // (policy, user's answer to the prompt, accepted, recorded in known_hosts)
    let cases = [
        (HostKeyPolicy::Strict, None, false, false),
        (HostKeyPolicy::Accept, None, true, true),
        (HostKeyPolicy::Ask, Some("trust"), true, true),
        (HostKeyPolicy::Ask, Some("no"), false, false),
        (HostKeyPolicy::Ask, None, false, false),
    ];
    runtime().block_on(async {
        for (policy, answer, accepted, recorded) in cases {
            let dir = tempfile::tempdir().unwrap();
            let known_hosts = dir.path().join("known_hosts");
            let (events, event_rx) = async_channel::unbounded();
            let prompts = runtime().spawn(async move {
                while let Ok(SshUiEvent::Prompt(prompt)) = event_rx.recv().await {
                    let _ = prompt.reply.send(answer.map(str::to_owned));
                }
            });
            let mut session = handler(policy, &known_hosts, events.clone());
            assert_eq!(
                session.check_server_key(&server_key).await.unwrap(),
                accepted,
                "{policy:?} with answer {answer:?}"
            );
            assert_eq!(known_hosts.is_file(), recorded, "{policy:?}");
            assert_eq!(
                session.key_error.lock().unwrap().is_some(),
                !accepted,
                "rejections explain why"
            );
            if accepted {
                // A recorded key is trusted without prompting under every policy.
                for later in [HostKeyPolicy::Strict, HostKeyPolicy::Ask] {
                    let mut again = handler(later, &known_hosts, events.clone());
                    assert!(again.check_server_key(&server_key).await.unwrap());
                }
                let contents = std::fs::read_to_string(&known_hosts).unwrap();
                let mut tokens = contents.split_whitespace();
                assert_eq!(tokens.next(), Some("[portus-policy.test]:2222"));
                assert_eq!(tokens.next(), Some("ssh-ed25519"));
                assert_eq!(tokens.next(), TEST_KEY.split_whitespace().nth(1));
            }
            prompts.abort();
        }

        // A recorded key that no longer matches is always refused.
        let dir = tempfile::tempdir().unwrap();
        let known_hosts = dir.path().join("known_hosts");
        std::fs::write(
            &known_hosts,
            "[portus-policy.test]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIjqBwfzsMB2V+Q93pHeQdEVdKPldxNgCtTpNYoOtyyn\n",
        )
        .unwrap();
        for policy in [HostKeyPolicy::Ask, HostKeyPolicy::Accept, HostKeyPolicy::Strict] {
            let (events, _event_rx) = async_channel::unbounded();
            let mut session = handler(policy, &known_hosts, events);
            assert!(!session.check_server_key(&server_key).await.unwrap());
            assert!(
                session.key_error.lock().unwrap().as_deref().is_some_and(|e| e.contains("changed")),
                "{policy:?}"
            );
        }
    });
}

fn sample_host(id: u64, name: &str, address: &str, user: &str, port: u16) -> HostProfile {
    HostProfile {
        id,
        name: name.into(),
        protocol: HostProtocol::Ssh,
        icon: HostIcon::Server,
        address: address.into(),
        username: user.into(),
        port,
        baud_rate: 115200,
        keychain_id: None,
        identity_file: String::new(),
        password: String::new(),
        jump_host: String::new(),
        jump_host_id: None,
        jump_relay_command: String::new(),
        jump_relay_keychain_id: None,
        jump_relay_password: String::new(),
        group: String::new(),
        tags: Vec::new(),
        last_connected: None,
        ..Default::default()
    }
}

#[test]
fn terminal_route_keeps_linked_credentials_on_each_hop() {
    use crate::settings::{KeychainEntry, KeychainKind};

    let mut host = sample_host(1, "Target", "target.example", "deploy", 22);
    let mut jump = sample_host(2, "Bastion", "jump.example", "relay", 2200);
    host.jump_host_id = Some(jump.id);
    host.jump_relay_keychain_id = Some(8);
    jump.jump_host = "edge.example:3000".into();
    jump.keychain_id = Some(7);
    jump.identity_file = "/keys/old".into();
    let settings = Settings {
        hosts: vec![jump],
        keychain: vec![
            KeychainEntry {
                id: 7,
                name: "Bastion key".into(),
                kind: KeychainKind::SshKey,
                key_path: "/keys/bastion".into(),
                secret: String::new(),
                notes: String::new(),
            },
            KeychainEntry {
                id: 8,
                name: "Relay password".into(),
                kind: KeychainKind::Password,
                key_path: String::new(),
                secret: "relay-secret".into(),
                notes: String::new(),
            },
        ],
        host_key_policy: HostKeyPolicy::Strict,
        ..Settings::default()
    };

    let (host, route) = SshRoute::prepare(&host, &settings);
    assert_eq!(host.jump_relay_password, "relay-secret");
    assert_eq!(route.host_key_policy, HostKeyPolicy::Strict);
    assert_eq!(route.jumps.len(), 2);
    assert_eq!(route.jumps[0].host, "edge.example");
    assert_eq!(route.jumps[0].port, 3000);
    assert_eq!(route.jumps[0].identity_file, "/keys/bastion");
    assert_eq!(route.jumps[1].host, "jump.example");
    assert_eq!(route.jumps[1].identity_file, "/keys/bastion");
}

#[test]
fn sftp_requires_ssh_without_an_interactive_jump_relay() {
    let mut host = sample_host(1, "Target", "target.example", "deploy", 22);
    assert!(supports_sftp(&host, &[]));
    for protocol in [HostProtocol::Mosh, HostProtocol::Telnet, HostProtocol::Serial] {
        host.protocol = protocol;
        assert!(!supports_sftp(&host, &[]));
    }

    host.protocol = HostProtocol::Ssh;
    host.jump_host = "relay@jump.example".into();
    host.jump_relay_command = " ;; \n ".into();
    assert!(supports_sftp(&host, &[]));
    host.jump_relay_command = "su - admin".into();
    assert!(!supports_sftp(&host, &[]));

    host.jump_host.clear();
    assert!(supports_sftp(&host, &[]));
    let jump = sample_host(2, "Bastion", "jump.example", "relay", 22);
    host.jump_host_id = Some(jump.id);
    assert!(!supports_sftp(&host, &[jump]));
}

struct PtyBenchCapture {
    count_output: AtomicBool,
    output_x: AtomicUsize,
    total: AtomicUsize,
    tail: Mutex<Vec<u8>>,
    armed: AtomicBool,
    echoed: Sender<Instant>,
}

struct PtyBenchTerminal {
    terminal: Terminal<SshTransport>,
    capture: Arc<PtyBenchCapture>,
    prompt_task: tokio::task::JoinHandle<()>,
    echoed: Receiver<Instant>,
    _telemetry_active: watch::Sender<bool>,
}

fn wait_for_output(capture: &PtyBenchCapture, marker: &[u8], timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if capture
            .tail
            .lock()
            .map(|tail| tail.windows(marker.len()).any(|window| window == marker))
            .unwrap_or(false)
        {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn require_output(capture: &PtyBenchCapture, marker: &[u8], timeout: Duration, label: &str) {
    if wait_for_output(capture, marker, timeout) {
        return;
    }
    let tail = capture
        .tail
        .lock()
        .map(|tail| String::from_utf8_lossy(&tail).into_owned())
        .unwrap_or_default();
    panic!(
        "PTY benchmark {label} marker timeout, bytes={}, tail={tail:?}",
        capture.total.load(Ordering::Relaxed)
    );
}

fn start_pty_bench_terminal(host: HostProfile, all_hosts: Vec<HostProfile>) -> PtyBenchTerminal {
    let (echoed_tx, echoed_rx) = mpsc::channel();
    let capture = Arc::new(PtyBenchCapture {
        count_output: AtomicBool::new(false),
        output_x: AtomicUsize::new(0),
        total: AtomicUsize::new(0),
        tail: Mutex::new(Vec::with_capacity(16 * 1024)),
        armed: AtomicBool::new(false),
        echoed: echoed_tx,
    });
    let hook_capture = Arc::clone(&capture);
    let (events, event_rx) = async_channel::bounded(64);
    let prompt_task = runtime().spawn(async move {
        while let Ok(event) = event_rx.recv().await {
            if let SshUiEvent::Prompt(prompt) = event {
                let answer = match prompt.kind {
                    SshPromptKind::HostKey { .. } => Some("trust".to_owned()),
                    _ => None,
                };
                let _ = prompt.reply.send(answer);
            } else if let SshUiEvent::Error(error) = event {
                eprintln!("pty benchmark SSH error: {error}");
            }
        }
    });
    let (_, control_rx) = SshControl::channel();
    let route = SshRoute {
        jumps: resolve_jump_chain(&host, &all_hosts).into(),
        ..Default::default()
    };
    let (telemetry_active, visibility) = watch::channel(true);
    let terminal = TerminalBuilder::new()
        .size(GridSize {
            columns: 120,
            rows: 40,
        })
        .on_output(move |bytes| {
            hook_capture.total.fetch_add(bytes.len(), Ordering::Relaxed);
            if hook_capture.count_output.load(Ordering::Acquire) {
                let count = bytes.iter().filter(|&&b| b == b'X').count();
                hook_capture.output_x.fetch_add(count, Ordering::Relaxed);
            }
            if hook_capture.armed.load(Ordering::Acquire)
                && bytes.contains(&b'Q')
            {
                let _ = hook_capture.echoed.send(Instant::now());
            }
            if let Ok(mut tail) = hook_capture.tail.lock() {
                tail.extend_from_slice(bytes);
                if tail.len() > 16 * 1024 {
                    let drain = tail.len() - 16 * 1024;
                    tail.drain(..drain);
                }
            }
        })
        .connect(|sink| {
            SshTransport::spawn(
                host,
                route,
                sink,
                events,
                control_rx,
                visibility,
                Arc::new(AtomicBool::new(false)),
            )
        })
        .expect("PTY benchmark transport");
    PtyBenchTerminal {
        terminal,
        capture,
        prompt_task,
        echoed: echoed_rx,
        _telemetry_active: telemetry_active,
    }
}

fn write_shell_command(terminal: &Terminal<SshTransport>, command: &str) {
    terminal
        .write(format!("{command}\r").as_bytes())
        .expect("PTY benchmark command write");
}

fn prepare_pty_shell(bench: &PtyBenchTerminal) {
    write_shell_command(
        &bench.terminal,
        "printf '\\n\\137\\137PORTUS_PTY_READY\\137\\137\\n'",
    );
    let ready = wait_for_output(
        &bench.capture,
        b"__PORTUS_PTY_READY__",
        Duration::from_secs(10)
    );
    if !ready {
        let tail = bench
            .capture
            .tail
            .lock()
            .map(|tail| String::from_utf8_lossy(&tail).into_owned())
            .unwrap_or_default();
        panic!(
            "PTY benchmark shell did not become ready, bytes={}, tail={tail:?}",
            bench.capture.total.load(Ordering::Relaxed)
        );
    }
}

fn finish_pty_bench(bench: PtyBenchTerminal) {
    let _ = bench.terminal.terminate();
    bench.prompt_task.abort();
}

#[test]
fn parses_single_and_chained_jump_targets() {
    assert_eq!(
        parse_jump_targets("bastion.example.com", "deploy"),
        vec![JumpTarget {
            username: "deploy".into(),
            host: "bastion.example.com".into(),
            port: 22,
        }]
    );
    assert_eq!(
        parse_jump_targets("ops@jump1:2222, [2001:db8::1]:2200", "root"),
        vec![
            JumpTarget {
                username: "ops".into(),
                host: "jump1".into(),
                port: 2222,
            },
            JumpTarget {
                username: "root".into(),
                host: "2001:db8::1".into(),
                port: 2200,
            },
        ]
    );
}

#[test]
fn resolves_jump_chain_with_credentials_and_cycle_guard() {
    let mut jump1 = sample_host(1, "Outer", "outer.example.com", "ops", 2222);
    jump1.password = "enc:v1:outer".into();
    jump1.identity_file = "~/.ssh/outer".into();

    let mut jump2 = sample_host(2, "Inner", "inner.example.com", "bastion", 22);
    jump2.jump_host_id = Some(1);
    jump2.password = "enc:v1:inner".into();

    let mut target = sample_host(3, "App", "10.0.0.10", "admin", 22);
    target.jump_host_id = Some(2);

    let all = vec![jump1.clone(), jump2.clone(), target.clone()];
    let chain = resolve_jump_chain(&target, &all);
    assert_eq!(
        chain,
        vec![
            JumpHop {
                username: "ops".into(),
                host: "outer.example.com".into(),
                port: 2222,
                identity_file: "~/.ssh/outer".into(),
                encrypted_password: "enc:v1:outer".into(),
            },
            JumpHop {
                username: "bastion".into(),
                host: "inner.example.com".into(),
                port: 22,
                identity_file: String::new(),
                encrypted_password: "enc:v1:inner".into(),
            },
        ]
    );

    // Cycle protection: jump1 -> jump2 -> jump1
    let mut cyc1 = jump1;
    cyc1.jump_host_id = Some(2);
    let cyc_all = vec![cyc1, jump2, target.clone()];
    assert_eq!(resolve_jump_chain(&target, &cyc_all).len(), 2);
}

#[test]
fn detects_password_prompts_shell_prompts_and_auth_failures() {
    assert!(is_password_prompt("Password: "));
    assert!(is_password_prompt("[sudo] password for deploy: "));
    assert!(is_password_prompt("admin@10.0.0.10's password:"));
    assert!(is_password_prompt("密码："));
    assert!(is_password_prompt("[sudo] deploy 的密码："));
    assert!(!is_password_prompt("Verification code: "));
    assert!(!is_password_prompt("Enter passphrase for key '/home/a/.ssh/id_ed25519': "));
    assert!(!is_password_prompt("user@host:~$ "));

    assert!(is_shell_prompt("user@bastion:~$ "));
    assert!(is_shell_prompt("[admin@bastion ~]$ "));
    assert!(is_shell_prompt("root@bastion:/# "));
    assert!(is_shell_prompt("➜  ~ "));
    assert!(!is_shell_prompt("Password: "));

    assert!(is_relay_auth_failure("su: Authentication failure\r\n"));
    assert!(is_relay_auth_failure("Sorry, try again.\r\n"));
    assert!(is_relay_auth_failure("su: 认证失败\r\n"));
    assert!(!is_relay_auth_failure("Welcome to Ubuntu 24.04"));

    assert_eq!(
        strip_ansi(b"\x1b[32madmin@jump\x1b[0m:\x1b[34m~\x1b[0m$ "),
        "admin@jump:~$ "
    );
    assert_eq!(
        strip_echoed_command("su admin\r\nPassword: ", "su admin"),
        "Password: "
    );
    assert_eq!(
        relay_command_lines("su - admin\n;; sudo -i").collect::<Vec<_>>(),
        vec!["su - admin", "sudo -i"]
    );
}

#[test]
fn builds_target_ssh_command() {
    let host = sample_host(1, "Prod", "10.0.0.10", "deploy", 2222);
    assert_eq!(
        build_target_ssh_command(&host),
        "ssh -p 2222 deploy@10.0.0.10"
    );
    let ipv6 = sample_host(2, "V6", "[2001:db8::1]", "root", 22);
    assert_eq!(
        build_target_ssh_command(&ipv6),
        "ssh -p 22 root@2001:db8::1"
    );
}

#[test]
#[ignore = "opt-in local sshd benchmark"]
fn benchmark_russh_connect_path_when_enabled() {
    let Ok(port) = std::env::var("PORTUS_BENCH_RUSSH_PORT") else {
        return;
    };
    let Ok(port) = port.parse::<u16>() else {
        panic!("invalid PORTUS_BENCH_RUSSH_PORT");
    };
    let identity = std::env::var("PORTUS_BENCH_RUSSH_IDENTITY")
        .expect("PORTUS_BENCH_RUSSH_IDENTITY");
    let samples = std::env::var("PORTUS_BENCH_RUSSH_SAMPLES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(5);
    let (events, event_rx) = async_channel::unbounded();
    let prompt_task = runtime().spawn(async move {
        while let Ok(event) = event_rx.recv().await {
            if let SshUiEvent::Prompt(prompt) = event {
                let answer = match prompt.kind {
                    SshPromptKind::HostKey { .. } => Some("trust".to_owned()),
                    _ => None,
                };
                let _ = prompt.reply.send(answer);
            }
        }
    });
    let mut host = sample_host(1, "bench", "127.0.0.1", "yuantang", port);
    host.identity_file = identity;
    if let Ok(jump_port) = std::env::var("PORTUS_BENCH_RUSSH_JUMP_PORT") {
        host.jump_host = format!("yuantang@127.0.0.1:{jump_port}");
    }
    let label = std::env::var("PORTUS_BENCH_RUSSH_LABEL")
        .unwrap_or_else(|_| "direct".to_owned());
    let (host, route) = SshRoute::prepare(&host, &Settings::default());
    let mut timings = Vec::with_capacity(samples);
    for _ in 0..samples {
        let started = Instant::now();
        let session = runtime()
            .block_on(connect_target_with_forwarding(
                &host,
                &route,
                &events,
                None,
            ))
            .expect("russh benchmark connection");
        timings.push(started.elapsed());
        let _ = runtime().block_on(session.disconnect(Disconnect::ByApplication, "", "en"));
    }
    prompt_task.abort();
    timings.sort_unstable();
    let median = timings[timings.len() / 2];
    let p95 = timings[(timings.len() * 95).div_ceil(100).saturating_sub(1)];
    eprintln!(
        "russh_{label}_connect_ms n={} median={:.3} p95={:.3} samples={:?}",
        timings.len(),
        median.as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        timings
            .iter()
            .map(|sample| sample.as_secs_f64() * 1000.0)
            .collect::<Vec<_>>()
    );
}

#[test]
#[ignore = "opt-in local sshd stream benchmark"]
fn benchmark_russh_raw_stream_path_when_enabled() {
    let Ok(port) = std::env::var("PORTUS_BENCH_RUSSH_PORT") else {
        return;
    };
    let port = port.parse::<u16>().expect("invalid benchmark port");
    let identity = std::env::var("PORTUS_BENCH_RUSSH_IDENTITY")
        .expect("PORTUS_BENCH_RUSSH_IDENTITY");
    let mode = std::env::var("PORTUS_BENCH_RUSSH_RAW")
        .unwrap_or_else(|_| "paste".to_owned());
    let samples = std::env::var("PORTUS_BENCH_RUSSH_SAMPLES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(3);
    let (events, event_rx) = async_channel::unbounded();
    let prompt_task = runtime().spawn(async move {
        while let Ok(event) = event_rx.recv().await {
            if let SshUiEvent::Prompt(prompt) = event {
                let answer = match prompt.kind {
                    SshPromptKind::HostKey { .. } => Some("trust".to_owned()),
                    _ => None,
                };
                let _ = prompt.reply.send(answer);
            }
        }
    });
    let mut host = sample_host(1, "bench", "127.0.0.1", "yuantang", port);
    host.identity_file = identity;
    let (host, route) = SshRoute::prepare(&host, &Settings::default());
    let mut timings = Vec::with_capacity(samples);
    for _ in 0..samples {
        let elapsed = runtime().block_on(async {
            let session = connect_target_with_forwarding(&host, &route, &events, None).await?;
            let mut channel = session.channel_open_session().await.map_err(|error| error.to_string())?;
            let command = if mode == "output" {
                "yes X | head -c 16777216"
            } else {
                "dd of=/dev/null bs=64k count=128 status=none"
            };
            channel.exec(true, command).await.map_err(|error| error.to_string())?;
            let started = Instant::now();
            if mode == "output" {
                while let Some(message) = channel.wait().await {
                    if matches!(message, ChannelMsg::Eof | ChannelMsg::Close) {
                        break;
                    }
                }
            } else {
                channel
                    .data_bytes(vec![b'X'; 8 * 1024 * 1024])
                    .await
                    .map_err(|error| error.to_string())?;
                channel.eof().await.map_err(|error| error.to_string())?;
                while let Some(message) = channel.wait().await {
                    if matches!(message, ChannelMsg::Eof | ChannelMsg::Close) {
                        break;
                    }
                }
            }
            let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
            Ok::<_, String>(started.elapsed())
        })
        .unwrap_or_else(|error| panic!("russh raw stream benchmark failed: {error}"));
        timings.push(elapsed);
    }
    prompt_task.abort();
    timings.sort_unstable();
    let median = timings[timings.len() / 2];
    let p95 = timings[(timings.len() * 95).div_ceil(100).saturating_sub(1)];
    eprintln!(
        "russh_raw_{}_ms n={} median={:.3} p95={:.3} samples={:?}",
        mode,
        timings.len(),
        median.as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        timings
            .iter()
            .map(|sample| sample.as_secs_f64() * 1000.0)
            .collect::<Vec<_>>()
    );
}

#[test]
#[ignore = "opt-in local sshd end-to-end PTY benchmark"]
fn benchmark_russh_end_to_end_pty_when_enabled() {
    let Ok(port) = std::env::var("PORTUS_BENCH_RUSSH_PORT") else {
        return;
    };
    let port = port.parse::<u16>().expect("invalid benchmark port");
    let identity = std::env::var("PORTUS_BENCH_RUSSH_IDENTITY")
        .expect("PORTUS_BENCH_RUSSH_IDENTITY");
    let samples = std::env::var("PORTUS_BENCH_RUSSH_SAMPLES")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(3);
    let jump_port = std::env::var("PORTUS_BENCH_RUSSH_JUMP_PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok());

    let username = std::env::var("PORTUS_BENCH_RUSSH_USER")
        .or_else(|_| std::env::var("USER"))
        .expect("benchmark sshd username");
    let scenarios = ["paste", "output", "output_block", "interactive"];
    for route in ["direct", "jump"] {
        if route == "jump" && jump_port.is_none() {
            continue;
        }
        let mut startup_timings = Vec::with_capacity(samples);
        let mut scenario_timings = scenarios
            .iter()
            .map(|scenario| (*scenario, Vec::with_capacity(samples)))
            .collect::<std::collections::HashMap<_, _>>();

        for _ in 0..samples {
            let make_host = || {
                let mut host = sample_host(1, "pty-bench", "127.0.0.1", &username, port);
                host.identity_file.clone_from(&identity);
                if route == "jump" {
                    host.jump_host = format!("{username}@127.0.0.1:{}", jump_port.unwrap());
                }
                host
            };

            let started = Instant::now();
            let bench = start_pty_bench_terminal(make_host(), Vec::new());
            prepare_pty_shell(&bench);
            startup_timings.push(started.elapsed());
            finish_pty_bench(bench);

            let payload = vec![b'X'; 8 * 1024 * 1024];
            let paste = {
                let bench = start_pty_bench_terminal(make_host(), Vec::new());
                prepare_pty_shell(&bench);
                write_shell_command(
                    &bench.terminal,
                    "stty -echo -icanon min 1 time 0; printf '\\n\\137\\137BWK_PASTE_ARMED\\137\\137\\n'; head -c 8388608 >/dev/null; printf '\\n\\137\\137BWK_PASTE_DONE\\137\\137\\n'",
                );
                require_output(
                    &bench.capture,
                    b"__BWK_PASTE_ARMED__",
                    Duration::from_secs(10),
                    "paste armed",
                );
                let started = Instant::now();
                bench
                    .terminal
                    .write(&payload)
                    .expect("PTY paste write");
                require_output(
                    &bench.capture,
                    b"__BWK_PASTE_DONE__",
                    Duration::from_secs(20),
                    "paste done",
                );
                let elapsed = started.elapsed();
                finish_pty_bench(bench);
                elapsed
            };
            scenario_timings
                .get_mut("paste")
                .expect("paste scenario")
                .push(paste);

            for (scenario, producer) in [
                ("output", "yes X | head -c 16777216"),
                ("output_block", r#"python3 -c 'import sys; block = b"X\n" * 32768; out = sys.stdout.buffer; [out.write(block) for _ in range(256)]; out.flush()'"#),
            ] {
                let bench = start_pty_bench_terminal(make_host(), Vec::new());
                prepare_pty_shell(&bench);
                write_shell_command(
                    &bench.terminal,
                    &format!("stty -echo opost onlcr; printf '\\n\\137\\137BWK_OUTPUT_ARMED\\137\\137\\n'; read -r go; {producer} && printf '\\033[0m\\n\\137\\137BWK_OUTPUT_DONE\\137\\137\\n'; read -r ack"),
                );
                require_output(
                    &bench.capture,
                    b"__BWK_OUTPUT_ARMED__",
                    Duration::from_secs(10),
                    "output armed",
                );
                bench.capture.count_output.store(true, Ordering::Release);
                let before = bench.capture.total.load(Ordering::Relaxed);
                let started = Instant::now();
                bench.terminal.write(b"\n").expect("PTY output release");
                require_output(
                    &bench.capture,
                    b"__BWK_OUTPUT_DONE__",
                    Duration::from_secs(60),
                    "output done",
                );
                // The raw hook runs before feed(). Observe the marker in the grid too.
                let deadline = Instant::now() + Duration::from_secs(2);
                while !bench.terminal.with_grid(|grid| {
                    (0..grid.size().rows).any(|row| grid.row_text(row).contains("__BWK_OUTPUT_DONE__"))
                }) {
                    assert!(Instant::now() < deadline, "output marker missing from grid");
                    thread::yield_now();
                }
                let elapsed = started.elapsed();
                assert_eq!(bench.capture.output_x.load(Ordering::Relaxed), 8 * 1024 * 1024);
                let received = bench.capture.total.load(Ordering::Relaxed) - before;
                assert!(received >= 24 * 1024 * 1024, "short PTY stream: {received}");
                scenario_timings.get_mut(scenario).unwrap().push(elapsed);
                finish_pty_bench(bench);
            }

            let interactive = {
                let bench = start_pty_bench_terminal(make_host(), Vec::new());
                prepare_pty_shell(&bench);
                write_shell_command(
                    &bench.terminal,
                    "stty -icanon min 1 time 0; printf '\\n\\137\\137BWK_INTERACTIVE_ARMED\\137\\137\\n'; dd bs=1 count=1 of=/dev/null status=none; printf '\\n\\137\\137BWK_INTERACTIVE_DONE\\137\\137\\n'",
                );
                require_output(
                    &bench.capture,
                    b"__BWK_INTERACTIVE_ARMED__",
                    Duration::from_secs(10),
                    "interactive armed",
                );
                bench.capture.armed.store(true, Ordering::Release);
                let started = Instant::now();
                bench.terminal.write(b"Q").expect("PTY input write");
                let echoed = bench
                    .echoed
                    .recv_timeout(Duration::from_secs(10))
                    .expect("PTY input echo");
                let elapsed = echoed.duration_since(started);
                require_output(
                    &bench.capture,
                    b"__BWK_INTERACTIVE_DONE__",
                    Duration::from_secs(10),
                    "interactive done",
                );
                finish_pty_bench(bench);
                elapsed
            };
            scenario_timings
                .get_mut("interactive")
                .expect("interactive scenario")
                .push(interactive);
        }

        startup_timings.sort_unstable();
        let startup_median = startup_timings[startup_timings.len() / 2];
        let startup_p95 = startup_timings
            [(startup_timings.len() * 95).div_ceil(100).saturating_sub(1)];
        eprintln!(
            "russh_pty_{route}_startup_ms n={} median={:.3} p95={:.3} samples={:?}",
            startup_timings.len(),
            startup_median.as_secs_f64() * 1000.0,
            startup_p95.as_secs_f64() * 1000.0,
            startup_timings
                .iter()
                .map(|sample| sample.as_secs_f64() * 1000.0)
                .collect::<Vec<_>>()
        );
        for scenario in scenarios {
            let timings = scenario_timings
                .get_mut(scenario)
                .expect("PTY scenario timings");
            timings.sort_unstable();
            let median = timings[timings.len() / 2];
            let p95 = timings[(timings.len() * 95).div_ceil(100).saturating_sub(1)];
            eprintln!(
                "russh_pty_{route}_{scenario}_ms n={} median={:.3} p95={:.3} samples={:?}",
                timings.len(),
                median.as_secs_f64() * 1000.0,
                p95.as_secs_f64() * 1000.0,
                timings
                    .iter()
                    .map(|sample| sample.as_secs_f64() * 1000.0)
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn parses_telemetry_with_and_without_docker_containers() {
    let plain = "14|4200 16384|61% 122G|0.42 0.38 0.31|14 days, 6 hours";
    let t1 = parse_telemetry(plain, 18).expect("plain telemetry");
    assert_eq!(t1.cpu_pct, 14);
    assert_eq!(t1.mem_used_mb, 4200);
    assert_eq!(t1.mem_total_mb, 16384);
    assert_eq!(t1.disk_pct, 61);
    assert_eq!(t1.disk_used, "122G");
    assert!(t1.containers.is_empty());

    let with_docker = concat!(
        "22|5120 16384|62% 124G|0.55 0.41 0.33|14 days\n",
        "===DOCKER_PS===\n",
        "api-gateway\tghcr.io/portus/api:v2\tUp 2 days\trunning\t0.0.0.0:443->8443/tcp\n",
        "certbot\tcertbot/certbot\tExited (0) 6h ago\texited\t\n",
        "===DOCKER_STATS===\n",
        "api-gateway\t6.40%\t284MiB / 1GiB\t27.73%\n"
    );
    let t2 = parse_telemetry(with_docker, 15).expect("docker telemetry");
    assert_eq!(t2.containers.len(), 2);
    assert_eq!(t2.containers[0].name, "api-gateway");
    assert!(t2.containers[0].running);
    assert!((t2.containers[0].cpu_pct - 6.4).abs() < 0.01);
    assert_eq!(t2.containers[0].mem_used, "284MiB");
    assert!((t2.containers[0].mem_pct - 27.73).abs() < 0.01);
    assert!(!t2.containers[1].running);
    assert_eq!(t2.containers[1].mem_used, "—");
}

#[test]
fn extracts_framed_telemetry_ignoring_echoed_command() {
    let raw = concat!(
        "printf '__BWK_TELE_B__\\n'; probe; printf '__BWK_TELE_E__\\n'\r\n",
        "__BWK_TELE_B__\r\n",
        "18|4096 16384|55% 110G|0.31 0.28 0.25|3 days\r\n",
        "===DOCKER_PS===\r\n",
        "web\tnginx:alpine\tUp 3 days\trunning\t80/tcp\r\n",
        "__BWK_TELE_E__\r\n",
        "root@prod:~# "
    );
    let payload = extract_framed_telemetry(raw).expect("framed payload");
    let tele = parse_telemetry(payload, 22).expect("parsed relay telemetry");
    assert_eq!(tele.cpu_pct, 18);
    assert_eq!(tele.containers.len(), 1);
    assert_eq!(tele.containers[0].name, "web");
}

#[test]
fn builds_safe_docker_logs_command() {
    let cmd = build_docker_logs_cmd("api-gateway", 500, false);
    assert!(cmd.contains("$DK logs --tail 500 -- api-gateway 2>&1"));
    assert!(!cmd.contains("--timestamps"));

    let quoted = build_docker_logs_cmd("my;rm -rf /", 100, true);
    assert!(quoted.contains("$DK logs --tail 100 --timestamps -- 'my;rm -rf /' 2>&1"));
}

#[test]
fn extracts_framed_docker_logs() {
    let raw = concat!(
        "__BWK_LOG_B__\r\n",
        "2026-11-26T05:00:00Z INFO starting\r\n",
        "2026-11-26T05:00:01Z ERROR failed\r\n",
        "__BWK_LOG_E__\r\n",
    );
    let logs = extract_framed_block(raw, DOCKER_LOG_FRAME_BEGIN, DOCKER_LOG_FRAME_END)
        .expect("framed logs");
    assert!(logs.contains("INFO starting"));
    assert!(logs.contains("ERROR failed"));
}

#[test]
fn loads_pem_rsa_private_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let key_path = dir.path().join("id_rsa.pem");
    let status = std::process::Command::new("ssh-keygen")
        .args(["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "", "-q", "-f"])
        .arg(&key_path)
        .status()
        .expect("run ssh-keygen");
    assert!(status.success(), "ssh-keygen failed");
    let pem = std::fs::read_to_string(&key_path).expect("read pem");
    assert!(pem.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
    let key = load_secret_key(&key_path, None).expect("load PEM RSA key");
    assert!(key.algorithm().is_rsa());
}

#[test]
fn channel_exit_tracker_distinguishes_clean_exit_from_drop_and_terminate() {
    let mut eof_first = ChannelExitTracker::default();
    assert!(
        eof_first.on_channel_msg(Some(&ChannelMsg::Eof)) == ChannelLoopStep::WaitForClose
    );
    assert!(
        eof_first.on_channel_msg(Some(&ChannelMsg::ExitStatus { exit_status: 0 }))
            == ChannelLoopStep::Continue
    );
    assert!(
        eof_first.on_channel_msg(Some(&ChannelMsg::Close)) == ChannelLoopStep::Break
    );
    assert_eq!(eof_first.exit_code, Some(0));
    assert!(eof_first.is_clean_remote_exit());

    let mut nonzero_exit = ChannelExitTracker::default();
    assert!(
        nonzero_exit.on_channel_msg(Some(&ChannelMsg::ExitStatus { exit_status: 2 }))
            == ChannelLoopStep::Continue
    );
    assert!(
        nonzero_exit.on_channel_msg(Some(&ChannelMsg::Close)) == ChannelLoopStep::Break
    );
    assert_eq!(nonzero_exit.exit_code, Some(2));
    assert!(nonzero_exit.is_clean_remote_exit());

    let mut close_without_status = ChannelExitTracker::default();
    assert!(
        close_without_status.on_channel_msg(Some(&ChannelMsg::Close))
            == ChannelLoopStep::Break
    );
    assert_eq!(close_without_status.exit_code, None);
    assert!(close_without_status.is_clean_remote_exit());

    let mut abrupt_drop = ChannelExitTracker::default();
    assert!(abrupt_drop.on_channel_msg(None) == ChannelLoopStep::Break);
    assert_eq!(abrupt_drop.exit_code, None);
    assert!(!abrupt_drop.is_clean_remote_exit());

    let mut local_terminate = ChannelExitTracker::default();
    local_terminate.mark_terminated();
    let _ = local_terminate.on_channel_msg(Some(&ChannelMsg::Close));
    assert!(!local_terminate.is_clean_remote_exit());
}

/// Opt-in end-to-end check against a local sshd. It records host keys in
/// `$HOME/.ssh/known_hosts` and installs `$HOME/.ssh/id_ed25519`, so point
/// HOME at a scratch directory and start a server that accepts both keys:
///
/// ```sh
/// PORTUS_SSHD_E2E_PORT=2299 PORTUS_SSHD_E2E_IDENTITY=/tmp/plain \
/// PORTUS_SSHD_E2E_ENCRYPTED_KEY=/tmp/encrypted \
/// HOME=$(mktemp -d) cargo test sshd_ -- --ignored --nocapture
/// ```
#[test]
#[ignore = "opt-in local sshd check; see the test for the required environment"]
fn sshd_host_key_policy_and_default_key_prompts_end_to_end_when_enabled() {
    let Ok(port) = std::env::var("PORTUS_SSHD_E2E_PORT") else {
        return;
    };
    let port: u16 = port.parse().expect("invalid PORTUS_SSHD_E2E_PORT");
    let identity = std::env::var("PORTUS_SSHD_E2E_IDENTITY").expect("PORTUS_SSHD_E2E_IDENTITY");
    let encrypted = std::env::var("PORTUS_SSHD_E2E_ENCRYPTED_KEY")
        .expect("PORTUS_SSHD_E2E_ENCRYPTED_KEY");
    let user = std::env::var("USER").expect("USER");

    let ssh_dir = dirs::home_dir().expect("home directory").join(".ssh");
    let known_hosts = ssh_dir.join("known_hosts");
    std::fs::create_dir_all(&ssh_dir).unwrap();
    std::fs::copy(&encrypted, ssh_dir.join("id_ed25519")).unwrap();
    let forget_known_hosts = || drop(std::fs::remove_file(&known_hosts));

    // Connects once and returns the error, if any, plus the prompts that were raised.
    let connect = |policy,
                   host_answer: Option<&'static str>,
                   identity: &str,
                   passphrase: &'static str| {
        runtime().block_on(async {
            let settings = Settings {
                host_key_policy: policy,
                ..Settings::default()
            };
            let mut host = sample_host(1, "e2e", "127.0.0.1", &user, port);
            host.identity_file = identity.to_owned();
            let (host, route) = SshRoute::prepare(&host, &settings);
            let (events, event_rx) = async_channel::unbounded();
            let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
            let log = Arc::clone(&asked);
            let responder = runtime().spawn(async move {
                while let Ok(event) = event_rx.recv().await {
                    let SshUiEvent::Prompt(prompt) = event else {
                        continue;
                    };
                    let answer = {
                        let mut log = log.lock().unwrap();
                        match &prompt.kind {
                            SshPromptKind::HostKey { .. } => {
                                log.push("host key");
                                host_answer.map(str::to_owned)
                            }
                            SshPromptKind::Passphrase { .. } => {
                                log.push("passphrase");
                                Some(passphrase.to_owned())
                            }
                            _ => None,
                        }
                    };
                    let _ = prompt.reply.send(answer);
                }
            });
            let result = match connect_target_with_forwarding(&host, &route, &events, None).await {
                Ok(session) => {
                    runtime().spawn(async move {
                        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    });
                    Ok(())
                }
                Err(error) => Err(error),
            };
            responder.abort();
            let asked = asked.lock().unwrap().clone();
            (result, asked)
        })
    };

    forget_known_hosts();
    let (strict, _) = connect(HostKeyPolicy::Strict, None, &identity, "");
    let strict = strict.unwrap_err();
    assert!(strict.contains("Strict") && strict.contains("SHA256:"), "{strict}");
    let (declined, _) = connect(HostKeyPolicy::Ask, Some("no"), &identity, "");
    assert!(declined.unwrap_err().contains("rejected"));
    assert!(!known_hosts.exists(), "refusals must not record keys");

    let (trusted, asked) = connect(HostKeyPolicy::Ask, Some("trust"), &identity, "");
    assert!(trusted.is_ok(), "{trusted:?}");
    assert_eq!(asked, ["host key"]);
    assert!(known_hosts.is_file());
    let (known, asked) = connect(HostKeyPolicy::Strict, None, &identity, "");
    assert!(known.is_ok(), "a recorded key is trusted without prompting");
    assert!(asked.is_empty(), "{asked:?}");

    forget_known_hosts();
    let (accepted, asked) = connect(HostKeyPolicy::Accept, None, &identity, "");
    assert!(accepted.is_ok());
    assert!(asked.is_empty(), "Accept never prompts: {asked:?}");
    assert!(known_hosts.is_file(), "Accept records the key on first use");

    // Without an explicit identity the encrypted default key is used once its
    // passphrase has been requested, like OpenSSH does.
    let (wrong, asked) = connect(HostKeyPolicy::Strict, None, "", "wrong-passphrase");
    assert!(wrong.is_err(), "a wrong passphrase must not authenticate");
    assert_eq!(asked, ["passphrase"]);
    let (right, asked) = connect(HostKeyPolicy::Strict, None, "", "secret-pass");
    assert!(right.is_ok(), "{}", right.clone().err().unwrap_or_default());
    assert_eq!(asked, ["passphrase"]);
}
