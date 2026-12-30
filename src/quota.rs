//! Read subscription limits through installed Codex, AGY, and Claude CLIs.
//! Remote probes run the same CLIs over SSH and never inspect credential files.

use crate::{
    credentials,
    model::{self, Server},
};
use regex::Regex;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const TIMEOUT: Duration = Duration::from_secs(25);
const MAX_RESPONSE: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Codex,
    Agy,
    Claude,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Agy => "AGY",
            Self::Claude => "Claude",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaState {
    /// Live quota numbers retrieved.
    Active,
    /// CLI works, but account has no subscription cycle quota (e.g. API billing).
    Neutral,
    /// CLI missing, not logged in, timed out, or failed.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderQuota {
    pub provider: Provider,
    pub compact: String,
    pub detail: String,
    pub state: QuotaState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaSnapshot {
    pub source: String,
    pub items: Vec<ProviderQuota>,
}

impl QuotaSnapshot {
    pub fn summary_tooltip(&self) -> String {
        let mut lines = vec![format!("额度详情（{}）· 点击刷新", self.source)];
        for item in &self.items {
            lines.push(String::new());
            lines.push(item.detail.clone());
        }
        lines.join("\n")
    }
}

/// Probe Codex, AGY, and Claude in parallel for the given local (`""`) or remote server.
pub fn fetch_all(id: &str, profile: Option<&Server>) -> QuotaSnapshot {
    let source = if id.is_empty() {
        "本机".to_string()
    } else {
        id.to_string()
    };
    let (codex, agy, claude) = std::thread::scope(|scope| {
        let codex = scope.spawn(|| fetch_codex(id, profile, &source));
        let agy = scope.spawn(|| fetch_agy(id, profile, &source));
        let claude = scope.spawn(|| fetch_claude(id, profile, &source));
        (
            codex
                .join()
                .unwrap_or_else(|_| unavailable(Provider::Codex, &source, "查询线程异常")),
            agy.join()
                .unwrap_or_else(|_| unavailable(Provider::Agy, &source, "查询线程异常")),
            claude
                .join()
                .unwrap_or_else(|_| unavailable(Provider::Claude, &source, "查询线程异常")),
        )
    });
    QuotaSnapshot {
        source,
        items: vec![codex, agy, claude],
    }
}

fn unavailable(provider: Provider, source: &str, reason: &str) -> ProviderQuota {
    ProviderQuota {
        provider,
        compact: format!("{} --", provider.name()),
        detail: format!("{}（{source}）\n  {reason}", provider.name()),
        state: QuotaState::Unavailable,
    }
}

fn find_local_cli(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|p| p.join(name))
                .find(|p| p.is_file())
        })
        .or_else(|| {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            [
                home.join(".local/bin").join(name),
                home.join("bin").join(name),
            ]
            .into_iter()
            .find(|p| p.is_file())
        })
        .unwrap_or_else(|| name.into())
}

fn remote_exec_script(bin: &str, args: &str) -> String {
    format!(
        "if command -v {bin} >/dev/null 2>&1; then exec {bin} {args}; \
         elif [ -x \"$HOME/.local/bin/{bin}\" ]; then exec \"$HOME/.local/bin/{bin}\" {args}; \
         elif [ -x \"$HOME/bin/{bin}\" ]; then exec \"$HOME/bin/{bin}\" {args}; \
         else exit 127; fi"
    )
}

fn build_command(
    id: &str,
    profile: Option<&Server>,
    bin: &str,
    local_args: &[&str],
    remote_args: &str,
) -> Result<Command, String> {
    let remote = !id.is_empty();
    let mut command = if remote {
        let ssh = model::ssh_command(id, profile)?;
        let mut command = Command::new(&ssh[0]);
        command.args([
            "-T",
            if profile.is_some_and(|p| p.password_saved) {
                "-oBatchMode=no"
            } else {
                "-oBatchMode=yes"
            },
            "-oStrictHostKeyChecking=yes",
            "-oConnectTimeout=5",
        ]);
        command.args(&ssh[1..]);
        command.arg(remote_exec_script(bin, remote_args));
        for (key, value) in credentials::ssh_environment(id, profile, true) {
            command.env(key, value);
        }
        command
    } else {
        let executable = find_local_cli(bin);
        let mut command = Command::new(executable);
        command.args(local_args);
        command
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Own a process group so a timed-out SSH child and its descendants are reaped.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    Ok(command)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn format_percent(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded.fract()).abs() < f64::EPSILON {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded:.1}")
    }
}

fn format_countdown(reset: u64, now: u64) -> Option<String> {
    if reset <= now {
        return None;
    }
    let total_mins = (reset - now).div_ceil(60);
    if total_mins >= 1440 {
        let days = total_mins / 1440;
        let hours = (total_mins % 1440) / 60;
        if hours > 0 {
            Some(format!("约{days}d {hours}h 后重置"))
        } else {
            Some(format!("约{days}d 后重置"))
        }
    } else if total_mins >= 60 {
        let hours = total_mins / 60;
        let mins = total_mins % 60;
        if mins > 0 {
            Some(format!("约{hours}h {mins}m 后重置"))
        } else {
            Some(format!("约{hours}h 后重置"))
        }
    } else {
        Some(format!("约{total_mins}m 后重置"))
    }
}

// ---------------------------------------------------------------------------
// Codex CLI (`codex app-server` JSON-RPC)
// ---------------------------------------------------------------------------

fn fetch_codex(id: &str, profile: Option<&Server>, source: &str) -> ProviderQuota {
    let remote = !id.is_empty();
    let mut command = match build_command(id, profile, "codex", &["app-server"], "app-server") {
        Ok(c) => c,
        Err(e) => return unavailable(Provider::Codex, source, &e),
    };
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(_) => {
            return unavailable(
                Provider::Codex,
                source,
                if remote {
                    "SSH 无法启动"
                } else {
                    "未安装或无法启动 Codex CLI"
                },
            );
        }
    };
    let result = query_codex(&mut child, TIMEOUT);
    let status_code = child.try_wait().ok().flatten().and_then(|s| s.code());
    stop_process_group(&mut child);
    match result {
        Ok(windows) => format_codex(source, &windows, now_secs()),
        Err(err) => {
            let reason = if status_code == Some(127) {
                "远端未安装 Codex CLI".to_string()
            } else {
                err
            };
            unavailable(Provider::Codex, source, &reason)
        }
    }
}

#[derive(Debug, PartialEq)]
struct CodexWindow {
    label: String,
    used: f64,
    reset: Option<u64>,
}

fn finite_number(value: Option<&Value>) -> Option<f64> {
    let value = value?.as_f64()?;
    value.is_finite().then_some(value)
}

fn duration_label(minutes: f64, fallback: &str) -> String {
    if minutes <= 0.0 {
        return fallback.into();
    }
    let (value, unit) = if minutes % 1440.0 == 0.0 {
        (minutes / 1440.0, "d")
    } else if minutes % 60.0 == 0.0 {
        (minutes / 60.0, "h")
    } else {
        (minutes, "m")
    };
    format!("{}{unit}", format_percent(value))
}

fn codex_windows(result: &Value) -> Vec<CodexWindow> {
    let limits = result
        .pointer("/rateLimitsByLimitId/codex")
        .filter(|v| v.as_object().is_some_and(|limits| !limits.is_empty()))
        .or_else(|| result.get("rateLimits").filter(|v| v.is_object()));
    let Some(limits) = limits else {
        return Vec::new();
    };
    [("primary", "主额度"), ("secondary", "次额度")]
        .into_iter()
        .filter_map(|(key, fallback)| {
            let value = limits.get(key)?.as_object()?;
            let used = finite_number(value.get("usedPercent"))?;
            if !(0.0..=100.0).contains(&used) {
                return None;
            }
            let reset = match value.get("resetsAt") {
                None | Some(Value::Null) => None,
                other => {
                    let seconds = finite_number(other)?;
                    if !(0.0..=253402300799.0).contains(&seconds) {
                        return None;
                    }
                    Some(seconds as u64)
                }
            };
            let minutes = finite_number(value.get("windowDurationMins")).unwrap_or(0.0);
            Some(CodexWindow {
                label: duration_label(minutes, fallback),
                used,
                reset,
            })
        })
        .collect()
}

fn format_codex(source: &str, windows: &[CodexWindow], now: u64) -> ProviderQuota {
    if windows.is_empty() {
        return ProviderQuota {
            provider: Provider::Codex,
            compact: "Codex 无额度".into(),
            detail: format!("Codex（{source}）\n  账号未提供订阅额度"),
            state: QuotaState::Neutral,
        };
    }
    let compact_parts: Vec<String> = windows
        .iter()
        .map(|w| match w.reset {
            Some(reset) if reset <= now => format!("{}待刷新", w.label),
            _ => format!("{}用{}%", w.label, format_percent(w.used)),
        })
        .collect();
    let detail_lines: Vec<String> = windows
        .iter()
        .map(|w| {
            let used = format_percent(w.used);
            let rem = format_percent((100.0 - w.used).clamp(0.0, 100.0));
            match w.reset {
                Some(reset) if reset <= now => format!("  {}：待刷新", w.label),
                Some(reset) => format!(
                    "  {}：已用 {used}% / 剩余 {rem}%（{}）",
                    w.label,
                    format_countdown(reset, now).unwrap_or_else(|| "待刷新".into())
                ),
                None => format!("  {}：已用 {used}% / 剩余 {rem}%（重置时间未知）", w.label),
            }
        })
        .collect();
    ProviderQuota {
        provider: Provider::Codex,
        compact: format!("Codex {}", compact_parts.join(" ")),
        detail: format!("Codex（{source}）\n{}", detail_lines.join("\n")),
        state: QuotaState::Active,
    }
}

fn send(child: &mut Child, message: Value) -> Result<(), String> {
    let input = child.stdin.as_mut().ok_or("CLI 输入已关闭")?;
    serde_json::to_writer(&mut *input, &message).map_err(|_| "CLI 请求编码失败")?;
    input
        .write_all(b"\n")
        .and_then(|_| input.flush())
        .map_err(|_| "CLI 连接已断开".into())
}

fn read_lines(mut output: impl Read, sender: mpsc::Sender<Result<Value, String>>) {
    let mut chunk = [0u8; 4096];
    let mut pending = Vec::new();
    loop {
        match output.read(&mut chunk) {
            Ok(0) => {
                let _ = sender.send(Err("CLI 连接已断开".into()));
                break;
            }
            Ok(count) => {
                for byte in &chunk[..count] {
                    if *byte == b'\n' {
                        if let Ok(value) = serde_json::from_slice::<Value>(&pending) {
                            let _ = sender.send(Ok(value));
                        }
                        pending.clear();
                    } else {
                        pending.push(*byte);
                        if pending.len() > MAX_RESPONSE {
                            let _ = sender.send(Err("CLI 响应过大".into()));
                            return;
                        }
                    }
                }
            }
            Err(_) => {
                let _ = sender.send(Err("CLI 读取失败".into()));
                break;
            }
        }
    }
}

fn receive(
    receiver: &Receiver<Result<Value, String>>,
    id: u64,
    deadline: Instant,
) -> Result<Value, String> {
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("查询超时")?;
        let response = receiver
            .recv_timeout(remaining)
            .map_err(|_| "查询超时".to_string())??;
        if response.get("id").and_then(Value::as_u64) == Some(id) {
            return Ok(response);
        }
    }
}

fn query_codex(child: &mut Child, timeout: Duration) -> Result<Vec<CodexWindow>, String> {
    let stdout = child.stdout.take().ok_or("CLI 输出不可用")?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || read_lines(stdout, sender));
    let deadline = Instant::now() + timeout;
    send(
        child,
        json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"zterm","version":env!("CARGO_PKG_VERSION")}}}),
    )?;
    if receive(&receiver, 1, deadline)?.get("error").is_some() {
        return Err("CLI 协议不兼容".into());
    }
    send(child, json!({"method":"initialized"}))?;
    send(child, json!({"id":2,"method":"account/rateLimits/read"}))?;
    let response = receive(&receiver, 2, deadline)?;
    if response.get("error").is_some() {
        return Err("无法获取：请检查 CLI 登录或网络".into());
    }
    Ok(codex_windows(
        response.get("result").ok_or("CLI 响应格式不正确")?,
    ))
}

// ---------------------------------------------------------------------------
// One-shot command runner (shared by AGY and Claude)
// ---------------------------------------------------------------------------

struct OneShotOutput {
    stdout: String,
    exit_code: Option<i32>,
}

fn run_oneshot(mut child: Child, timeout: Duration) -> Result<OneShotOutput, String> {
    // Close stdin immediately so non-interactive CLIs never block waiting for input.
    drop(child.stdin.take());
    let stdout = child.stdout.take().ok_or("CLI 输出不可用")?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = stdout;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => {
                    let _ = sender.send(Ok(buf));
                    return;
                }
                Ok(n) => {
                    if buf.len() + n > MAX_RESPONSE {
                        let _ = sender.send(Err("CLI 响应过大".to_string()));
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                Err(_) => {
                    let _ = sender.send(Err("CLI 读取失败".to_string()));
                    return;
                }
            }
        }
    });
    let deadline = Instant::now() + timeout;
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .unwrap_or_default();
    let bytes = match receiver.recv_timeout(remaining) {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(err)) => {
            stop_process_group(&mut child);
            return Err(err);
        }
        Err(_) => {
            stop_process_group(&mut child);
            return Err("查询超时".into());
        }
    };
    let mut exit_code = None;
    let wait_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < wait_deadline {
        if let Ok(Some(status)) = child.try_wait() {
            exit_code = status.code();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if exit_code.is_none() {
        stop_process_group(&mut child);
        exit_code = child.try_wait().ok().flatten().and_then(|s| s.code());
    }
    Ok(OneShotOutput {
        stdout: String::from_utf8_lossy(&bytes).into_owned(),
        exit_code,
    })
}

// ---------------------------------------------------------------------------
// AGY CLI (`agy usage --json`)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
struct AgyBucket {
    window_key: String,
    window_label: String,
    remaining_pct: u32,
    reset_epoch: Option<u64>,
    reset_raw: Option<String>,
}

#[derive(Debug, PartialEq)]
struct AgyGroup {
    short_name: String,
    full_name: String,
    buckets: Vec<AgyBucket>,
}

fn fetch_agy(id: &str, profile: Option<&Server>, source: &str) -> ProviderQuota {
    let remote = !id.is_empty();
    let mut command = match build_command(id, profile, "agy", &["usage", "--json"], "usage --json")
    {
        Ok(c) => c,
        Err(e) => return unavailable(Provider::Agy, source, &e),
    };
    let child = match command.spawn() {
        Ok(c) => c,
        Err(_) => {
            return unavailable(
                Provider::Agy,
                source,
                if remote {
                    "SSH 无法启动"
                } else {
                    "未安装或无法启动 AGY CLI"
                },
            );
        }
    };
    match run_oneshot(child, TIMEOUT) {
        Ok(out) => {
            if out.exit_code == Some(127) {
                return unavailable(Provider::Agy, source, "远端未安装 AGY CLI");
            }
            match parse_agy_usage(&out.stdout) {
                Ok(groups) => format_agy(source, &groups, now_secs()),
                Err(reason) => unavailable(Provider::Agy, source, &reason),
            }
        }
        Err(reason) => unavailable(Provider::Agy, source, &reason),
    }
}

fn agy_group_names(raw: &str) -> (String, String) {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("gemini") {
        ("G".into(), "Gemini".into())
    } else if lower.contains("claude") || lower.contains("gpt") {
        ("C".into(), "Claude/GPT".into())
    } else {
        let short = raw
            .split_whitespace()
            .next()
            .unwrap_or("AGY")
            .chars()
            .take(6)
            .collect();
        (short, raw.trim().into())
    }
}

fn agy_window_info(window: &str, name: &str) -> (String, String, u8) {
    let combined = format!("{window} {name}").to_ascii_lowercase();
    if combined.contains("5h") || combined.contains("five hour") || combined.contains("5-hour") {
        ("5h".into(), "5h".into(), 0)
    } else if combined.contains("week") || combined.contains("7d") {
        ("weekly".into(), "周".into(), 1)
    } else if !window.trim().is_empty() {
        (window.trim().into(), window.trim().into(), 2)
    } else {
        ("quota".into(), "额度".into(), 2)
    }
}

fn parse_json_output(stdout: &str) -> Option<Value> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        if value.is_object() {
            return Some(value);
        }
    }
    for line in trimmed.lines().rev() {
        let candidate = line.trim();
        if candidate.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(candidate) {
                if value.is_object() {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn parse_agy_usage(stdout: &str) -> Result<Vec<AgyGroup>, String> {
    let value = parse_json_output(stdout)
        .ok_or_else(|| "无法解析 AGY 输出：请检查 agy 登录或网络".to_string())?;
    if let Some(status) = value.get("status").and_then(Value::as_str) {
        if !status.eq_ignore_ascii_case("SUCCESS") {
            let msg = value
                .get("error")
                .and_then(Value::as_str)
                .or_else(|| value.get("response").and_then(Value::as_str))
                .unwrap_or("AGY 返回非成功状态");
            return Err(msg.trim().chars().take(120).collect());
        }
    }
    if let Some(groups) = value
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
    {
        let mut parsed = Vec::new();
        for group in groups {
            let raw_name = group.get("name").and_then(Value::as_str).unwrap_or("AGY");
            let (short_name, full_name) = agy_group_names(raw_name);
            let mut items: Vec<(u8, AgyBucket)> = Vec::new();
            if let Some(buckets) = group.get("buckets").and_then(Value::as_array) {
                for bucket in buckets {
                    let Some(fraction) = finite_number(bucket.get("remaining_fraction")) else {
                        continue;
                    };
                    if !(0.0..=1.0001).contains(&fraction) {
                        continue;
                    }
                    let pct = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
                    let window = bucket.get("window").and_then(Value::as_str).unwrap_or("");
                    let name = bucket.get("name").and_then(Value::as_str).unwrap_or("");
                    let (window_key, window_label, order) = agy_window_info(window, name);
                    let reset_raw = bucket
                        .get("reset_time")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from);
                    let reset_epoch = reset_raw.as_deref().and_then(parse_rfc3339_utc);
                    items.push((
                        order,
                        AgyBucket {
                            window_key,
                            window_label,
                            remaining_pct: pct,
                            reset_epoch,
                            reset_raw,
                        },
                    ));
                }
            }
            items.sort_by_key(|(order, _)| *order);
            let buckets: Vec<AgyBucket> = items.into_iter().map(|(_, b)| b).collect();
            if !buckets.is_empty() {
                parsed.push(AgyGroup {
                    short_name,
                    full_name,
                    buckets,
                });
            }
        }
        return Ok(parsed);
    }
    Err("AGY 响应未包含额度分组".into())
}

fn format_agy(source: &str, groups: &[AgyGroup], now: u64) -> ProviderQuota {
    if groups.is_empty() {
        return ProviderQuota {
            provider: Provider::Agy,
            compact: "AGY 无额度".into(),
            detail: format!("AGY（{source}）\n  账号未提供额度信息"),
            state: QuotaState::Neutral,
        };
    }
    let compact_groups: Vec<String> = groups
        .iter()
        .map(|g| {
            let pcts: Vec<u32> = g.buckets.iter().map(|b| b.remaining_pct).collect();
            if pcts.len() >= 2 && pcts.iter().all(|p| *p == pcts[0]) {
                format!("{}剩{}%", g.short_name, pcts[0])
            } else {
                let joined = pcts
                    .iter()
                    .map(|p| format!("{p}%"))
                    .collect::<Vec<_>>()
                    .join("/");
                format!("{}剩{joined}", g.short_name)
            }
        })
        .collect();
    let detail_lines: Vec<String> = groups
        .iter()
        .map(|g| {
            let parts: Vec<String> = g
                .buckets
                .iter()
                .map(|b| {
                    let reset_note = match b.reset_epoch {
                        Some(ts) => format_countdown(ts, now)
                            .map(|c| format!("（{c}）"))
                            .unwrap_or_else(|| "（待刷新）".into()),
                        None => b
                            .reset_raw
                            .as_ref()
                            .map(|r| format!("（{r}）"))
                            .unwrap_or_default(),
                    };
                    format!("{} 剩余 {}%{reset_note}", b.window_label, b.remaining_pct)
                })
                .collect();
            format!("  {}：{}", g.full_name, parts.join(" · "))
        })
        .collect();
    ProviderQuota {
        provider: Provider::Agy,
        compact: format!("AGY {}", compact_groups.join(" ")),
        detail: format!("AGY（{source}）\n{}", detail_lines.join("\n")),
        state: QuotaState::Active,
    }
}

// ---------------------------------------------------------------------------
// Claude Code CLI (`claude -p /usage --output-format json --no-session-persistence`)
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
struct ClaudeWindow {
    label: String,
    percent: f64,
    is_remaining: bool,
    reset_epoch: Option<u64>,
    reset_text: Option<String>,
}

#[derive(Debug, PartialEq)]
enum ClaudeParsed {
    Windows(Vec<ClaudeWindow>),
    ApiBilling(Option<String>),
}

fn fetch_claude(id: &str, profile: Option<&Server>, source: &str) -> ProviderQuota {
    let remote = !id.is_empty();
    let mut command = match build_command(
        id,
        profile,
        "claude",
        &[
            "-p",
            "/usage",
            "--output-format",
            "json",
            "--no-session-persistence",
        ],
        "-p /usage --output-format json --no-session-persistence",
    ) {
        Ok(c) => c,
        Err(e) => return unavailable(Provider::Claude, source, &e),
    };
    let child = match command.spawn() {
        Ok(c) => c,
        Err(_) => {
            return unavailable(
                Provider::Claude,
                source,
                if remote {
                    "SSH 无法启动"
                } else {
                    "未安装或无法启动 Claude CLI"
                },
            );
        }
    };
    match run_oneshot(child, TIMEOUT) {
        Ok(out) => {
            if out.exit_code == Some(127) {
                return unavailable(Provider::Claude, source, "远端未安装 Claude CLI");
            }
            match parse_claude_usage(&out.stdout) {
                Ok(parsed) => format_claude(source, &parsed, now_secs()),
                Err(reason) => unavailable(Provider::Claude, source, &reason),
            }
        }
        Err(reason) => unavailable(Provider::Claude, source, &reason),
    }
}

fn parse_claude_rate_limits_json(root: &Value) -> Vec<ClaudeWindow> {
    let limits = root
        .get("rate_limits")
        .or_else(|| root.get("rateLimits"))
        .and_then(Value::as_object);
    let Some(limits) = limits else {
        return Vec::new();
    };
    [
        (&["five_hour", "fiveHour", "primary", "session"][..], "5h"),
        (&["seven_day", "sevenDay", "secondary", "weekly"][..], "7d"),
    ]
    .into_iter()
    .filter_map(|(keys, label)| {
        let obj = keys
            .iter()
            .find_map(|k| limits.get(*k))
            .and_then(Value::as_object)?;
        let (percent, is_remaining) = if let Some(used) = finite_number(
            obj.get("used_percentage")
                .or_else(|| obj.get("usedPercent")),
        ) {
            (used, false)
        } else if let Some(rem) = finite_number(
            obj.get("remaining_percentage")
                .or_else(|| obj.get("remainingPercent")),
        ) {
            (rem, true)
        } else if let Some(util) = finite_number(obj.get("utilization")) {
            let pct = if util <= 1.0 { util * 100.0 } else { util };
            (pct, false)
        } else {
            return None;
        };
        if !(0.0..=100.0).contains(&percent) {
            return None;
        }
        let reset_val = obj.get("resets_at").or_else(|| obj.get("resetsAt"));
        let (reset_epoch, reset_text) = match reset_val {
            Some(Value::Number(_)) => (
                finite_number(reset_val)
                    .filter(|s| (0.0..=253402300799.0).contains(s))
                    .map(|s| s as u64),
                None,
            ),
            Some(Value::String(s)) => {
                let epoch = parse_rfc3339_utc(s.trim());
                let text = if epoch.is_none() && !s.trim().is_empty() {
                    Some(s.trim().to_string())
                } else {
                    None
                };
                (epoch, text)
            }
            _ => (None, None),
        };
        Some(ClaudeWindow {
            label: label.into(),
            percent,
            is_remaining,
            reset_epoch,
            reset_text,
        })
    })
    .collect()
}

fn parse_claude_usage_text(text: &str) -> Vec<ClaudeWindow> {
    static PCT_RE: OnceLock<Regex> = OnceLock::new();
    static RESET_RE: OnceLock<Regex> = OnceLock::new();
    let pct_re = PCT_RE
        .get_or_init(|| Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*%\s*(used|remaining|left)").unwrap());
    let reset_re = RESET_RE.get_or_init(|| Regex::new(r"(?i)resets?\s+([^\n·|]+)").unwrap());

    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut windows = Vec::new();
    let mut seen_5h = false;
    let mut seen_7d = false;

    for (idx, line) in lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        let label = if !seen_5h
            && (lower.contains("current session")
                || lower.contains("5-hour")
                || lower.contains("five hour")
                || lower.starts_with("5h"))
        {
            "5h"
        } else if !seen_7d
            && (lower.contains("current week")
                || lower.contains("7-day")
                || lower.contains("weekly")
                || lower.starts_with("7d"))
        {
            "7d"
        } else {
            continue;
        };

        let window_slice = &lines[idx..(idx + 3).min(lines.len())];
        let mut percent_match = None;
        let mut reset_text = None;
        for candidate in window_slice {
            if percent_match.is_none() {
                if let Some(cap) = pct_re.captures(candidate) {
                    if let Ok(val) = cap[1].parse::<f64>() {
                        if (0.0..=100.0).contains(&val) {
                            let kind = cap[2].to_ascii_lowercase();
                            percent_match = Some((val, kind != "used"));
                        }
                    }
                }
            }
            if reset_text.is_none() {
                if let Some(cap) = reset_re.captures(candidate) {
                    let t = cap[1].trim();
                    if !t.is_empty() {
                        reset_text = Some(t.to_string());
                    }
                }
            }
        }
        if let Some((percent, is_remaining)) = percent_match {
            if label == "5h" {
                seen_5h = true;
            } else {
                seen_7d = true;
            }
            let reset_epoch = reset_text.as_deref().and_then(parse_rfc3339_utc);
            windows.push(ClaudeWindow {
                label: label.into(),
                percent,
                is_remaining,
                reset_epoch,
                reset_text,
            });
        }
    }
    windows
}

fn parse_claude_usage(stdout: &str) -> Result<ClaudeParsed, String> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err("Claude CLI 未返回数据".into());
    }
    if let Some(value) = parse_json_output(trimmed) {
        if value.get("is_error").and_then(Value::as_bool) == Some(true) {
            let msg = value
                .get("result")
                .and_then(Value::as_str)
                .unwrap_or("Claude CLI 返回错误");
            return Err(msg.trim().chars().take(120).collect());
        }
        let structured = parse_claude_rate_limits_json(&value);
        if !structured.is_empty() {
            return Ok(ClaudeParsed::Windows(structured));
        }
        let result_text = value.get("result").and_then(Value::as_str).unwrap_or("");
        let parsed_text = parse_claude_usage_text(result_text);
        if !parsed_text.is_empty() {
            return Ok(ClaudeParsed::Windows(parsed_text));
        }
        if result_text.contains("Total cost:")
            || result_text
                .to_ascii_lowercase()
                .contains("api usage billing")
        {
            let cost_line = result_text
                .lines()
                .find(|l| l.contains("Total cost:"))
                .map(|l| l.trim().to_string());
            return Ok(ClaudeParsed::ApiBilling(cost_line));
        }
        if !result_text.trim().is_empty() {
            return Err(result_text.trim().chars().take(120).collect());
        }
    }
    let parsed_plain = parse_claude_usage_text(trimmed);
    if !parsed_plain.is_empty() {
        return Ok(ClaudeParsed::Windows(parsed_plain));
    }
    if trimmed.contains("Total cost:") {
        return Ok(ClaudeParsed::ApiBilling(None));
    }
    Err("无法解析 Claude /usage 输出：请检查登录状态".into())
}

fn format_claude(source: &str, parsed: &ClaudeParsed, now: u64) -> ProviderQuota {
    match parsed {
        ClaudeParsed::ApiBilling(cost) => {
            let extra = cost
                .as_deref()
                .map(|c| format!("\n  /usage 返回：{c}"))
                .unwrap_or_default();
            ProviderQuota {
                provider: Provider::Claude,
                compact: "Claude API计费".into(),
                detail: format!(
                    "Claude（{source}）\n  当前为 API 计费模式（未提供订阅周期额度）{extra}"
                ),
                state: QuotaState::Neutral,
            }
        }
        ClaudeParsed::Windows(windows) => {
            let compact_parts: Vec<String> = windows
                .iter()
                .map(|w| {
                    let tag = if w.is_remaining { "剩" } else { "用" };
                    format!("{}{tag}{}%", w.label, format_percent(w.percent))
                })
                .collect();
            let detail_lines: Vec<String> = windows
                .iter()
                .map(|w| {
                    let (used, rem) = if w.is_remaining {
                        (
                            format_percent((100.0 - w.percent).clamp(0.0, 100.0)),
                            format_percent(w.percent),
                        )
                    } else {
                        (
                            format_percent(w.percent),
                            format_percent((100.0 - w.percent).clamp(0.0, 100.0)),
                        )
                    };
                    let reset_note = match w.reset_epoch {
                        Some(ts) => format_countdown(ts, now)
                            .map(|c| format!("（{c}）"))
                            .unwrap_or_else(|| "（待刷新）".into()),
                        None => w
                            .reset_text
                            .as_ref()
                            .map(|t| format!("（重置：{t}）"))
                            .unwrap_or_default(),
                    };
                    format!("  {}：已用 {used}% / 剩余 {rem}%{reset_note}", w.label)
                })
                .collect();
            ProviderQuota {
                provider: Provider::Claude,
                compact: format!("Claude {}", compact_parts.join(" ")),
                detail: format!("Claude（{source}）\n{}", detail_lines.join("\n")),
                state: QuotaState::Active,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Minimal pure-Rust RFC3339 timestamp parser (no extra crate dependencies)
// ---------------------------------------------------------------------------

fn parse_rfc3339_utc(input: &str) -> Option<u64> {
    let s = input.trim();
    if s.len() < 20 {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !(bytes[10] == b'T' || bytes[10] == b't' || bytes[10] == b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: u32 = s[11..13].parse().ok()?;
    let minute: u32 = s[14..16].parse().ok()?;
    let second: u32 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut tz = &s[19..];
    if let Some(rest) = tz.strip_prefix('.') {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        tz = &rest[digits..];
    }
    let offset_secs: i64 = if tz.eq_ignore_ascii_case("Z") {
        0
    } else if tz.len() == 6
        && (tz.starts_with('+') || tz.starts_with('-'))
        && tz.as_bytes()[3] == b':'
    {
        let sign: i64 = if tz.starts_with('+') { 1 } else { -1 };
        let oh: i64 = tz[1..3].parse().ok()?;
        let om: i64 = tz[4..6].parse().ok()?;
        if oh > 23 || om > 59 {
            return None;
        }
        sign * (oh * 3600 + om * 60)
    } else {
        return None;
    };
    let days = days_from_civil(year, month, day)?;
    let secs = days * 86_400 + i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second)
        - offset_secs;
    u64::try_from(secs).ok()
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe as i64 - 719_468)
}

fn stop_process_group(child: &mut Child) {
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGTERM);
    }
    for _ in 0..20 {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_notifications_and_invalid_windows() {
        let bytes = b"{\"method\":\"account/updated\"}\n{\"id\":2,\"result\":{\"rateLimits\":{\"primary\":{\"usedPercent\":0,\"windowDurationMins\":300,\"resetsAt\":2000},\"secondary\":{\"usedPercent\":101}}}}\n";
        let (sender, receiver) = mpsc::channel();
        read_lines(&bytes[..], sender);
        let result = receive(&receiver, 2, Instant::now() + Duration::from_secs(1)).unwrap();
        let windows = codex_windows(&result["result"]);
        assert_eq!(
            windows,
            vec![CodexWindow {
                label: "5h".into(),
                used: 0.0,
                reset: Some(2000)
            }]
        );
        let formatted = format_codex("本机", &windows, 2500);
        assert_eq!(formatted.compact, "Codex 5h待刷新");
        assert!(formatted.detail.contains("待刷新"));

        let active = format_codex("本机", &windows, 1000);
        assert_eq!(active.compact, "Codex 5h用0%");
        assert!(active.detail.contains("已用 0% / 剩余 100%"));
    }

    #[test]
    fn rejects_unexpected_response_size() {
        let (sender, receiver) = mpsc::channel();
        read_lines(vec![b'x'; MAX_RESPONSE + 1].as_slice(), sender);
        assert_eq!(receiver.recv().unwrap().unwrap_err(), "CLI 响应过大");
    }

    #[test]
    fn parses_agy_usage_json_and_formats_compact_and_tooltip() {
        let sample = r#"{
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.71194786, "reset_time": "2027-01-05T01:30:01Z"},
                                {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.8128515, "reset_time": "2026-12-30T11:14:44Z"}
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 1},
                                {"id": "3p-5h", "window": "5h", "remaining_fraction": 1}
                            ]
                        }
                    ]
                }
            }
        }"#;
        let groups = parse_agy_usage(sample).unwrap();
        assert_eq!(groups.len(), 2);
        // 5h should be sorted before weekly
        assert_eq!(groups[0].buckets[0].window_key, "5h");
        assert_eq!(groups[0].buckets[0].remaining_pct, 81);
        assert_eq!(groups[0].buckets[1].window_key, "weekly");
        assert_eq!(groups[0].buckets[1].remaining_pct, 71);

        let now = parse_rfc3339_utc("2026-12-30T09:11:44Z").unwrap();
        let quota = format_agy("本机", &groups, now);
        assert_eq!(quota.state, QuotaState::Active);
        assert_eq!(quota.compact, "AGY G剩81%/71% C剩100%");
        assert!(quota
            .detail
            .contains("Gemini：5h 剩余 81%（约2h 3m 后重置）"));
        assert!(quota.detail.contains("周 剩余 71%（约5d 16h 后重置）"));
        assert!(quota
            .detail
            .contains("Claude/GPT：5h 剩余 100% · 周 剩余 100%"));
    }

    #[test]
    fn parses_claude_usage_subscription_and_api_billing() {
        let sub_json = r#"{"is_error":false,"result":"Current session\n  24% used\n  Resets 7pm (Asia/Shanghai)\nCurrent week (all models)\n  62% used\n  Resets Jan 5, 2am"}"#;
        let parsed = parse_claude_usage(sub_json).unwrap();
        let quota = format_claude("dev", &parsed, 1000);
        assert_eq!(quota.state, QuotaState::Active);
        assert_eq!(quota.compact, "Claude 5h用24% 7d用62%");
        assert!(quota
            .detail
            .contains("5h：已用 24% / 剩余 76%（重置：7pm (Asia/Shanghai)）"));
        assert!(quota
            .detail
            .contains("7d：已用 62% / 剩余 38%（重置：Jan 5, 2am）"));

        let api_json = r#"{"is_error":false,"result":"Total cost:            $0.0000\nTotal duration (API):  0s"}"#;
        let api_parsed = parse_claude_usage(api_json).unwrap();
        let api_quota = format_claude("本机", &api_parsed, 1000);
        assert_eq!(api_quota.state, QuotaState::Neutral);
        assert_eq!(api_quota.compact, "Claude API计费");
        assert!(api_quota.detail.contains("API 计费模式"));

        let structured = r#"{"is_error":false,"rate_limits":{"five_hour":{"used_percentage":15,"resets_at":5600},"seven_day":{"used_percentage":40,"resets_at":90000}}}"#;
        let structured_parsed = parse_claude_usage(structured).unwrap();
        let sq = format_claude("本机", &structured_parsed, 2000);
        assert_eq!(sq.compact, "Claude 5h用15% 7d用40%");
        assert!(sq.detail.contains("约1h 后重置"));
    }

    #[test]
    fn parses_rfc3339_timestamps() {
        assert_eq!(parse_rfc3339_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339_utc("2024-02-29T12:30:45Z"), Some(1709209845));
        assert_eq!(
            parse_rfc3339_utc("2026-12-30T19:14:44+08:00"),
            parse_rfc3339_utc("2026-12-30T11:14:44Z")
        );
        assert_eq!(parse_rfc3339_utc("invalid"), None);
    }

    #[test]
    #[ignore]
    fn live_local_fetch_all() {
        let snapshot = fetch_all("", None);
        for item in &snapshot.items {
            println!("COMPACT: [{}] {:?}", item.compact, item.state);
            println!("DETAIL:\n{}\n", item.detail);
        }
        assert_eq!(snapshot.items.len(), 3);
    }
}
