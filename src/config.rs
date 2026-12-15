use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, HashSet};

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Bot {
    pub name: String,
    pub provider: String,
    pub instructions: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    pub sandbox: Option<String>,
    #[serde(default)]
    pub executable: String,
    #[serde(default = "total")]
    pub timeout: u64,
    #[serde(default = "idle")]
    pub idle_timeout: u64,
}
fn total() -> u64 {
    1800
}
fn idle() -> u64 {
    600
}
fn budget() -> usize {
    3
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Squad {
    pub name: String,
    pub members: Vec<String>,
    #[serde(default)]
    pub instructions: String,
    #[serde(default = "budget")]
    pub max_handoffs: usize,
    #[serde(default)]
    pub required_files: Map<String, Vec<String>>,
    #[serde(skip)]
    pub channels: Map<String, String>,
    #[serde(skip)]
    pub draft_only: Map<String, Vec<String>>,
    #[serde(rename = "leader")]
    _leader: Option<String>,
    #[serde(rename = "workflow")]
    _workflow: Option<String>,
}
#[derive(Deserialize, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub auto_update: bool,
    pub update_interval: String,
    pub channel: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_update: true,
            update_interval: "24h".into(),
            channel: "stable".into(),
        }
    }
}
impl Settings {
    pub fn interval(&self) -> Result<u64> {
        ensure!(
            matches!(self.channel.as_str(), "stable" | "beta"),
            "channel must be stable or beta"
        );
        let s = &self.update_interval;
        let (num, unit) = ["m", "h", "d"]
            .into_iter()
            .zip([60, 3600, 86400])
            .find_map(|(end, m)| s.strip_suffix(end).map(|n| (n, m)))
            .context("update_interval must be a duration like 24h")?;
        num.parse::<u64>()?
            .checked_mul(unit)
            .filter(|n| *n > 0)
            .context("invalid update interval")
    }
}
#[derive(Deserialize, Debug)]
pub struct Registry {
    pub bots: Map<String, Bot>,
    #[serde(default)]
    pub squads: Map<String, Squad>,
    #[serde(default)]
    pub righty: Settings,
    #[serde(default)]
    publishing: Map<String, Map<String, String>>,
    #[serde(default)]
    drafts: Map<String, Map<String, Vec<String>>>,
}
fn valid(k: &str) -> bool {
    k.starts_with(|c: char| c.is_ascii_lowercase())
        && k.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
fn include(line: &str) -> Option<&str> {
    let s = line.trim_start().strip_prefix("@include")?;
    (s.is_empty() || s.starts_with(char::is_whitespace)).then(|| s.trim())
}
fn expand(src: &str, cfg: &Path) -> Result<String> {
    let mut out = vec![];
    for line in src.split('\n') {
        if let Some(name) = include(line) {
            let f = if let Some(p) = name.strip_prefix("~/") {
                home()?.join(p)
            } else {
                cfg.parent().unwrap().join(name)
            };
            ensure!(
                matches!(
                    f.extension()
                        .and_then(|s| s.to_str())
                        .map(str::to_lowercase)
                        .as_deref(),
                    Some("md" | "txt")
                ) && f.is_file(),
                "invalid instruction file {}",
                f.display()
            );
            let data = fs::read_to_string(&f)?;
            ensure!(
                !data.trim().is_empty() && !data.lines().any(|l| include(l).is_some()),
                "empty or nested include {}",
                f.display()
            );
            out.push(data.trim().to_owned());
        } else {
            out.push(line.to_owned());
        }
    }
    Ok(out.join("\n"))
}
impl Registry {
    pub fn load(path: &Path) -> Result<Self> {
        let mut c: Self =
            toml::from_str(&fs::read_to_string(path).with_context(|| {
                format!("Cannot read {}. Run righty install.", path.display())
            })?)?;
        c.righty.interval()?;
        ensure!(!c.bots.is_empty(), "No bots configured");
        let mut names = HashSet::new();
        for (key, name) in c
            .bots
            .iter()
            .map(|(k, b)| (k, &b.name))
            .chain(c.squads.iter().map(|(k, s)| (k, &s.name)))
        {
            ensure!(
                valid(key)
                    && key.len() <= 31
                    && !name.trim().is_empty()
                    && !name.contains(['\r', '\n'])
                    && name.chars().count() <= 64
                    && names.insert(name.to_lowercase()),
                "invalid or duplicate role {key}"
            );
        }
        for (k, b) in &mut c.bots {
            let efforts = match b.provider.as_str() {
                "agy" => "none low medium high xhigh max",
                "grok" => "low medium high",
                "codex" => "none minimal low medium high xhigh max ultra persistent",
                _ => bail!("{k}: unknown provider"),
            };
            ensure!(
                b.effort.is_empty() || efforts.split_whitespace().any(|e| e == b.effort),
                "{k}: unsupported effort"
            );
            ensure!(
                b.executable.is_empty() || Path::new(&b.executable).is_absolute(),
                "{k}: executable must be absolute"
            );
            ensure!(
                b.model.trim() == b.model
                    && !b.instructions.trim().is_empty()
                    && (1..=3600).contains(&b.timeout)
                    && (1..=3600).contains(&b.idle_timeout),
                "{k}: invalid model, instructions or timeout"
            );
            ensure!(
                matches!(b.sandbox.as_deref(), None | Some("read-only"))
                    || (b.provider == "codex" && b.sandbox.as_deref() == Some("workspace-write")),
                "{k}: unsupported sandbox"
            );
            b.instructions = expand(&b.instructions, path)?;
        }
        for (k, s) in &mut c.squads {
            ensure!(
                !c.bots.contains_key(k)
                    && s.name == s.name.trim()
                    && matches!(s._workflow.as_deref(), None | Some("" | "wechat-article"))
                    && !s.members.is_empty()
                    && s.members.iter().all(|m| c.bots.contains_key(m))
                    && s.members.iter().collect::<HashSet<_>>().len() == s.members.len()
                    && (1..=12).contains(&s.max_handoffs),
                "{k}: invalid roster or budget"
            );
            s.channels = c.publishing.remove(k).unwrap_or_default();
            s.draft_only = c.drafts.remove(k).unwrap_or_default();
            for (id, prefix) in &s.channels {
                let url = url::Url::parse(prefix)?;
                ensure!(
                    valid(id)
                        && url.scheme() == "https"
                        && url.host_str().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                        && url.query().is_none()
                        && url.fragment().is_none()
                        && prefix.ends_with('/')
                        && !s.draft_only.contains_key(id),
                    "{id}: invalid publication channel"
                );
            }
            ensure!(
                s.required_files.keys().all(|n| s.channels.contains_key(n)),
                "unknown publishing channel"
            );
            for (id, patterns) in s.required_files.iter().chain(&s.draft_only) {
                ensure!(
                    valid(id)
                        && !patterns.is_empty()
                        && patterns.iter().all(|p| !p.trim().is_empty()
                            && Path::new(p)
                                .components()
                                .all(|x| matches!(x, std::path::Component::Normal(_)))
                            && glob::Pattern::new(p).is_ok()),
                    "{id}: invalid deliverable patterns"
                );
            }
            s.instructions = expand(&s.instructions, path)?;
        }
        ensure!(
            c.publishing.is_empty() && c.drafts.is_empty(),
            "unknown squad for publishing or drafts"
        );
        Ok(c)
    }
    pub fn squad(&self, key: &str) -> Result<&Squad> {
        self.squads.get(key).context("unknown squad")
    }
    pub fn bot(&self, key: &str) -> Result<&Bot> {
        self.bots.get(key).context("unknown bot")
    }
}
impl Squad {
    pub fn draft(&self) -> String {
        if self.draft_only.is_empty() {
            return String::new();
        }
        include_str!("../assets/draft.md").replace(
            "{names}",
            &self
                .draft_only
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        )
    }
    pub fn prompt(&self, suffix: &str) -> String {
        let mut text = include_str!("../assets/leader.md").replace("{suffix}", suffix);
        if !self.draft_only.is_empty() {
            text = format!(
                "{}\nBefore editing a draft call check_draft_{suffix} for the reviewed version.\n{text}",
                self.draft()
            )
        }
        text
    }
    pub fn member(&self, key: &str, b: &Bot) -> Bot {
        let mut bot = b.clone();
        let mut selected = false;
        let header = format!("@{key}");
        for line in self.instructions.lines() {
            if let Some(h) = line
                .strip_prefix("##")
                .filter(|h| h.starts_with(char::is_whitespace))
            {
                selected = h.trim() == header;
                if selected {
                    bot.instructions.push('\n')
                }
            } else if selected {
                bot.instructions.push('\n');
                bot.instructions.push_str(line)
            }
        }
        bot
    }
}
