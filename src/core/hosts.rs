//! `/etc/hosts` management and port forwarding, through the one privileged helper.
//!
//! run.dev writes a clearly-marked block to `/etc/hosts` so that custom `.local`
//! (or any) domains resolve to loopback without a full DNS server.
//!
//! Root work goes through [`HELPER_PATH`], a root-owned script with three fixed operations, run with
//! `sudo -n`. The sudoers rule names exactly those three command lines (security review S5): no free
//! arguments, no pfctl or iptables grant, and the helper itself checks that every hosts line is a
//! loopback entry, so a process running as the user cannot point a real domain elsewhere.
//!
//! # Author
//! Daniel Tamas <hello@danieltamas.com>

use anyhow::{Context, Result};

const VIBE_MARKER_START: &str = "# >>> run.dev managed — do not edit";
const VIBE_MARKER_END: &str = "# <<< run.dev managed";
const HOSTS_PATH: &str = "/etc/hosts";
/// `/opt` is root-owned on macOS and Linux; `/usr/local/bin` belongs to the user under Intel Homebrew,
/// and a user-writable helper is a root shell for anyone running as the user.
pub const HELPER_DIR: &str = "/opt/rundev";
pub const HELPER_PATH: &str = "/opt/rundev/rundev-helper";
/// Installed by run.dev 0.3 with a sudoers rule that also granted pfctl or iptables; setup removes it.
pub const OLD_HELPER_PATH: &str = "/usr/local/bin/rundev-hosts-helper";
const HELPER_VERSION: &str = "# rundev-helper 2";
const HELPER_OPERATIONS: [&str; 3] = ["hosts", "clear", "forward"];

/// The redirect run.dev's pf anchor holds: browser traffic on 80 and 443 to the proxy listeners.
const PF_RULES: &str = "rdr pass on lo0 proto tcp from any to any port 80 -> 127.0.0.1 port 1111\n\
                        rdr pass on lo0 proto tcp from any to any port 443 -> 127.0.0.1 port 1112\n";

/// macOS part of the root install: write the anchor file, then give /etc/pf.conf one `rdr-anchor "rundev"` next to the
/// other translation anchors and a `load anchor` line at the end, dropping the lines 0.3 appended after the filter
/// rules (out of pf's required order). The new file must parse (`pfctl -nf`) before it replaces the old one. The
/// main ruleset is reloaded only when it lacks the anchor point; the passwordless `forward` never reloads it.
const PF_SETUP: &str = r##"cat > "$stage/pf-anchor" <<'RUNDEV_PF_EOF'
@PF_RULES@RUNDEV_PF_EOF
install -o 0 -g 0 -m 644 "$stage/pf-anchor" /etc/pf.anchors/rundev
awk '
  $0 == "# run.dev port forwarding" || $0 == "rdr-anchor \"rundev\"" || $0 == "anchor \"rundev\"" || index($0, "load anchor \"rundev\"") == 1 { next }
  { line[++n] = $0
    if ($0 ~ /^(nat-anchor|rdr-anchor|nat |rdr |binat)/) at = n
    else if (!at && $0 ~ /^(set |scrub)/) opt = n }
  END {
    pos = at ? at : opt
    if (pos == 0) print "rdr-anchor \"rundev\""
    for (i = 1; i <= n; i++) { print line[i]; if (i == pos) print "rdr-anchor \"rundev\"" }
    print "load anchor \"rundev\" from \"/etc/pf.anchors/rundev\""
  }' /etc/pf.conf > "$stage/pf.conf"
if ! cmp -s "$stage/pf.conf" /etc/pf.conf; then
  pfctl -nf "$stage/pf.conf" >/dev/null 2>&1 || { echo 'the updated /etc/pf.conf does not parse; it was left as it was' >&2; exit 1; }
  install -o 0 -g 0 -m 644 "$stage/pf.conf" /etc/.rundev-pf.conf.new
  mv -f /etc/.rundev-pf.conf.new /etc/pf.conf
fi
pfctl -s nat 2>/dev/null | grep -q 'rdr-anchor "rundev"' || pfctl -f /etc/pf.conf >/dev/null 2>&1 || true
"##;

/// `@START@`, `@END@` and `@VERSION@` are filled by [`helper_script`] so the markers have one source.
const HELPER_TEMPLATE: &str = r#"#!/bin/sh
@VERSION@
# The only code run.dev runs as root. Three fixed operations, no free arguments:
#   hosts    replace the run.dev block of /etc/hosts with the loopback entries read from stdin
#   clear    remove the run.dev block from /etc/hosts
#   forward  redirect ports 80 and 443 to the run.dev proxy on 1111 and 1112
set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
START='@START@'
END='@END@'

flush_dns() {
    if command -v dscacheutil >/dev/null 2>&1; then
        dscacheutil -flushcache 2>/dev/null || true
        killall -HUP mDNSResponder 2>/dev/null || true
    elif command -v resolvectl >/dev/null 2>&1; then
        resolvectl flush-caches 2>/dev/null || true
    elif command -v nscd >/dev/null 2>&1; then
        nscd -i hosts 2>/dev/null || true
    fi
}

# $1: a file with the block's entries; empty or missing means no block.
write_hosts() {
    next=$(mktemp /etc/.rundev-hosts.XXXXXX)
    awk -v s="$START" -v e="$END" '{ t = $0; gsub(/^[ \t]+|[ \t]+$/, "", t) } t == s { skip = 1; next } t == e { skip = 0; next } !skip' /etc/hosts > "$next"
    if [ -s "${1:-}" ]; then
        # The end marker always starts its own line, even when the entries lack a final newline (finding 4).
        { printf '%s\n' "$START"; cat "$1"; [ -z "$(tail -c 1 "$1")" ] || echo; printf '%s\n' "$END"; } >> "$next"
    fi
    chown 0:0 "$next"
    chmod 644 "$next"
    mv -f "$next" /etc/hosts
    flush_dns
}

case "${1:-}" in
hosts)
    block=$(mktemp)
    head -c 65537 > "$block"
    if [ "$(wc -c < "$block")" -gt 65536 ]; then
        rm -f "$block"
        echo "rundev-helper: refused hosts entries over 64 KiB" >&2
        exit 1
    fi
    if grep -Evq '^(127\.0\.0\.1|::1) +[A-Za-z0-9._-]+( +[A-Za-z0-9._-]+)*$' "$block"; then
        rm -f "$block"
        echo "rundev-helper: refused a line that is not a loopback hosts entry" >&2
        exit 1
    fi
    write_hosts "$block"
    rm -f "$block"
    ;;
clear)
    write_hosts ""
    ;;
forward)
    if command -v pfctl >/dev/null 2>&1; then
        # Only run.dev's own anchor is loaded; the main ruleset and other software's anchors (VPNs, the system's)
        # are never flushed or replaced. `rundev setup` puts the anchor point into /etc/pf.conf. -E takes an enable
        # reference instead of switching pf on for everyone.
        printf '%s\n' @PF_RULES@ | pfctl -a rundev -f - >/dev/null 2>&1 || true
        pfctl -E >/dev/null 2>&1 || true
    elif command -v iptables >/dev/null 2>&1; then
        for pair in 80:1111 443:1112; do
            from=${pair%:*}
            to=${pair#*:}
            iptables -t nat -C OUTPUT -d 127.0.0.1 -p tcp --dport "$from" -j REDIRECT --to-port "$to" 2>/dev/null \
                || iptables -t nat -A OUTPUT -d 127.0.0.1 -p tcp --dport "$from" -j REDIRECT --to-port "$to"
        done
    fi
    ;;
*)
    echo "usage: rundev-helper hosts|clear|forward" >&2
    exit 2
    ;;
esac
"#;

/// The helper as installed at [`HELPER_PATH`].
pub fn helper_script() -> String {
    HELPER_TEMPLATE
        .replace("@VERSION@", HELPER_VERSION)
        .replace("@START@", VIBE_MARKER_START)
        .replace("@END@", VIBE_MARKER_END)
        .replace("@PF_RULES@", &PF_RULES.lines().map(|rule| format!("'{rule}'")).collect::<Vec<_>>().join(" "))
}

/// The sudoers rule: the helper's three command lines for `user`, nothing else.
pub fn sudoers_rule(user: &str) -> String {
    let commands: Vec<String> = HELPER_OPERATIONS
        .iter()
        .map(|op| format!("{HELPER_PATH} {op}"))
        .collect();
    format!(
        "# rundev sudoers\n{user} ALL=(root) NOPASSWD: {}\n",
        commands.join(", ")
    )
}

/// The whole install as one root shell command for `sudo sh -c` (security review S5, fix-review finding 1). The
/// helper and the sudoers rule travel inside the command itself, as quoted heredocs, and are staged in a directory
/// root creates: nothing a process of the owner can change is read after the password prompt. The command refuses a
/// `/opt` that is not a root-owned, non-writable directory, checks the rule with `visudo` before it can lock sudo,
/// swaps both files in with a rename, and removes the 0.3 helper.
pub fn install_command(user: &str) -> String {
    // GNU and BSD stat take different flags; a fallback chain would mix their outputs (fix-review finding 2).
    let (owner, mode) = if cfg!(target_os = "macos") {
        ("stat -f %u", "stat -f %Lp")
    } else {
        ("stat -c %u", "stat -c %a")
    };
    format!(
        "set -eu\n\
         if [ -e /opt ]; then\n\
           [ -d /opt ] && [ ! -L /opt ] || {{ echo '/opt is not a directory' >&2; exit 1; }}\n\
           [ \"$({owner} /opt)\" = 0 ] || {{ echo '/opt is not owned by root' >&2; exit 1; }}\n\
           case \"$({mode} /opt)\" in *[2367]?|*[2367]) echo '/opt is writable by others' >&2; exit 1;; esac\n\
         fi\n\
         stage=$(mktemp -d /var/tmp/.rundev-setup.XXXXXX)\n\
         trap 'rm -rf \"$stage\"' EXIT\n\
         cat > \"$stage/rundev-helper\" <<'RUNDEV_HELPER_EOF'\n{helper}RUNDEV_HELPER_EOF\n\
         cat > \"$stage/sudoers\" <<'RUNDEV_SUDOERS_EOF'\n{sudoers}RUNDEV_SUDOERS_EOF\n\
         visudo -cf \"$stage/sudoers\" >/dev/null\n\
         mkdir -p {HELPER_DIR}\n\
         chown 0:0 {HELPER_DIR}\n\
         chmod 755 {HELPER_DIR}\n\
         install -o 0 -g 0 -m 755 \"$stage/rundev-helper\" {HELPER_DIR}/.rundev-helper.new\n\
         mv -f {HELPER_DIR}/.rundev-helper.new {HELPER_PATH}\n\
         install -o 0 -g 0 -m 440 \"$stage/sudoers\" /etc/sudoers.d/.rundev.new\n\
         mv -f /etc/sudoers.d/.rundev.new /etc/sudoers.d/rundev\n\
         rm -f {OLD_HELPER_PATH}\n\
         {pf}",
        helper = helper_script(),
        sudoers = sudoers_rule(user),
        pf = if cfg!(target_os = "macos") { PF_SETUP.replace("@PF_RULES@", PF_RULES) } else { String::new() },
    )
}

/// True when the installed helper is this version, so its sudoers rule names these operations.
pub fn is_helper_current() -> bool {
    std::fs::read_to_string(HELPER_PATH).is_ok_and(|c| c.lines().nth(1) == Some(HELPER_VERSION))
}

/// Run one helper operation with `sudo -n`; never prompts, so it is safe from the daemon.
fn run_helper(operation: &str, input: Option<&str>) -> Result<()> {
    use std::io::Write;
    use std::process::Stdio;
    if !is_helper_current() {
        anyhow::bail!("The run.dev helper is missing or out of date. Run `rundev setup` once (it asks for your password).");
    }
    let mut child = std::process::Command::new("/usr/bin/sudo")
        .args(["-n", HELPER_PATH, operation])
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to start the run.dev helper")?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(text.as_bytes())
            .context("Failed to send hosts entries to the run.dev helper")?;
    }
    let out = child
        .wait_with_output()
        .context("The run.dev helper did not finish")?;
    if !out.status.success() {
        anyhow::bail!(
            "The run.dev helper failed on `{operation}`: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Redirect 80 and 443 to the proxy listeners through the helper's fixed `forward` operation.
pub fn forward_ports() -> Result<()> {
    run_helper("forward", None)
}

pub fn update_hosts(domains: &[(String, Vec<String>)]) -> Result<()> {
    let current = std::fs::read_to_string(HOSTS_PATH).context("Failed to read /etc/hosts")?;
    let wanted = block_entries(domains, &remove_run_block(&current));
    if current_block_entries(&current) == wanted {
        return Ok(());
    }
    let mut input = wanted.join("\n");
    input.push('\n');
    run_helper("hosts", Some(&input))
}

pub fn cleanup_hosts() -> Result<()> {
    let current = std::fs::read_to_string(HOSTS_PATH).context("Failed to read /etc/hosts")?;
    if !current.lines().any(|l| l.trim() == VIBE_MARKER_START) {
        return Ok(());
    }
    run_helper("clear", None)
}

/// The entry lines now between the markers; empty when there is no block.
fn current_block_entries(content: &str) -> Vec<String> {
    let mut entries = vec![];
    let mut in_block = false;
    for line in content.lines() {
        match line.trim() {
            VIBE_MARKER_START => in_block = true,
            VIBE_MARKER_END => in_block = false,
            entry if in_block => entries.push(entry.to_string()),
            _ => {}
        }
    }
    entries
}

/// What the helper writes, as a file: kept for the tests that pin the block format.
#[cfg(test)]
fn build_hosts_content(existing: &str, domains: &[(String, Vec<String>)]) -> String {
    let without_block = remove_run_block(existing);
    let block = generate_block(domains, &without_block);
    format!("{}\n{}\n", without_block.trim_end(), block)
}

fn remove_run_block(content: &str) -> String {
    let mut result = Vec::new();
    let mut in_block = false;

    for line in content.lines() {
        if line.trim() == VIBE_MARKER_START {
            in_block = true;
            continue;
        }
        if line.trim() == VIBE_MARKER_END {
            in_block = false;
            continue;
        }
        if !in_block {
            result.push(line);
        }
    }

    result.join("\n")
}

/// IPv4 and IPv6 loopback lines for each project's domains, skipping domains already mapped outside the
/// run.dev block (Happy Eyeballs needs both families, or Chrome falls back to the real host).
fn block_entries(domains: &[(String, Vec<String>)], existing_hosts: &str) -> Vec<String> {
    let mut lines = vec![];
    for (_project_domain, all_domains) in domains {
        let to_add: Vec<&str> = all_domains
            .iter()
            .filter(|d| !has_external_entry(d, existing_hosts))
            .map(String::as_str)
            .collect();
        if !to_add.is_empty() {
            let joined = to_add.join(" ");
            lines.push(format!("127.0.0.1  {joined}"));
            lines.push(format!("::1        {joined}"));
        }
    }
    lines
}

#[cfg(test)]
fn generate_block(domains: &[(String, Vec<String>)], existing_hosts: &str) -> String {
    let mut lines = vec![VIBE_MARKER_START.to_string()];
    lines.extend(block_entries(domains, existing_hosts));
    lines.push(VIBE_MARKER_END.to_string());
    lines.join("\n")
}

fn has_external_entry(domain: &str, hosts: &str) -> bool {
    hosts.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.is_empty() {
            return false;
        }
        trimmed.split_whitespace().skip(1).any(|h| h == domain)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── block generation ─────────────────────────────────────────────────────

    #[test]
    fn generate_block_single_project() {
        let domains = vec![("myapp.local".to_string(), vec!["myapp.local".to_string()])];
        let block = generate_block(&domains, "");
        assert!(block.contains(VIBE_MARKER_START));
        assert!(block.contains(VIBE_MARKER_END));
        assert!(block.contains("127.0.0.1  myapp.local"));
        assert!(block.contains("::1        myapp.local"));
    }

    #[test]
    fn generate_block_multiple_domains() {
        let domains = vec![(
            "proj.local".to_string(),
            vec!["proj.local".to_string(), "api.proj.local".to_string()],
        )];
        let block = generate_block(&domains, "");
        assert!(block.contains("127.0.0.1  proj.local api.proj.local"));
    }

    #[test]
    fn generate_block_skips_externally_mapped_domain() {
        let external = "127.0.0.1 mamp.local\n";
        let domains = vec![(
            "mamp.local".to_string(),
            vec!["mamp.local".to_string(), "api.mamp.local".to_string()],
        )];
        let block = generate_block(&domains, external);
        // mamp.local already exists externally — only api.mamp.local should be added
        assert!(!block.contains("127.0.0.1  mamp.local api.mamp.local"));
        assert!(block.contains("api.mamp.local"));
    }

    #[test]
    fn has_external_entry_detects_mapped_domain() {
        let hosts = "127.0.0.1 myapp.local api.myapp.local\n::1 localhost\n";
        assert!(has_external_entry("myapp.local", hosts));
        assert!(has_external_entry("api.myapp.local", hosts));
        assert!(!has_external_entry("other.local", hosts));
    }

    #[test]
    fn has_external_entry_ignores_comments() {
        let hosts = "# 127.0.0.1 commented.local\n127.0.0.1 real.local\n";
        assert!(!has_external_entry("commented.local", hosts));
        assert!(has_external_entry("real.local", hosts));
    }

    // ── remove_run_block ────────────────────────────────────────────────────

    #[test]
    fn remove_block_strips_managed_section() {
        let hosts = format!(
            "127.0.0.1 localhost\n{}\n127.0.0.1  myapp.local\n{}\n",
            VIBE_MARKER_START, VIBE_MARKER_END
        );
        let result = remove_run_block(&hosts);
        assert!(!result.contains(VIBE_MARKER_START));
        assert!(!result.contains("myapp.local"));
        assert!(result.contains("127.0.0.1 localhost"));
    }

    #[test]
    fn remove_block_no_op_when_no_block() {
        let hosts = "127.0.0.1 localhost\n::1 localhost\n";
        let result = remove_run_block(hosts);
        assert_eq!(result, "127.0.0.1 localhost\n::1 localhost");
    }

    // ── build_hosts_content ──────────────────────────────────────────────────

    #[test]
    fn build_content_replaces_existing_block() {
        let existing = format!(
            "127.0.0.1 localhost\n{}\n127.0.0.1  old.local\n{}\n",
            VIBE_MARKER_START, VIBE_MARKER_END
        );
        let domains = vec![("new.local".to_string(), vec!["new.local".to_string()])];
        let result = build_hosts_content(&existing, &domains);
        assert!(result.contains("new.local"));
        assert!(!result.contains("old.local"));
        assert!(result.contains("127.0.0.1 localhost"));
    }

    #[test]
    fn build_content_adds_block_to_plain_hosts() {
        let existing = "127.0.0.1 localhost\n";
        let domains = vec![("app.local".to_string(), vec!["app.local".to_string()])];
        let result = build_hosts_content(existing, &domains);
        assert!(result.contains("127.0.0.1 localhost"));
        assert!(result.contains("app.local"));
        assert!(result.contains(VIBE_MARKER_START));
        assert!(result.contains(VIBE_MARKER_END));
    }

    // ── change detection ─────────────────────────────────────────────────────

    #[test]
    fn identical_content_detected_as_unchanged() {
        let domains = vec![("app.local".to_string(), vec!["app.local".to_string()])];
        let base = "127.0.0.1 localhost\n";
        let built = build_hosts_content(base, &domains);
        // Building again from the same base+block should produce identical output
        let rebuilt = build_hosts_content(&built, &domains);
        assert_eq!(built, rebuilt);
    }

    /// Both run as root and cannot be run here: `sh -n` at least proves they parse, heredocs included.
    #[test]
    fn install_command_and_helper_are_valid_shell() {
        for script in [install_command("someone"), helper_script()] {
            let status = std::process::Command::new("/bin/sh")
                .args(["-n", "-c", &script])
                .status()
                .unwrap();
            assert!(status.success(), "sh -n rejected:\n{script}");
        }
        assert!(install_command("someone")
            .contains("someone ALL=(root) NOPASSWD: /opt/rundev/rundev-helper hosts"));
    }
}
