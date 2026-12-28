#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashCommandId {
    Commits,
    Tree,
    Changes,
    Branches,
    Fetch,
    Pull,
    Prs,
    Explore,
    Web,
    Qr,
    Clear,
    Help,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashCommand {
    pub id: SlashCommandId,
    pub name: &'static str,
    pub description: &'static str,
    pub short_desc: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        id: SlashCommandId::Commits,
        name: "/commits",
        description: "Browse repository commit history",
        short_desc: "Commit history",
    },
    SlashCommand {
        id: SlashCommandId::Tree,
        name: "/tree",
        description: "Visual Git commit graph & branches",
        short_desc: "Commit graph",
    },
    SlashCommand {
        id: SlashCommandId::Changes,
        name: "/changes",
        description: "Working tree changes (staged, unstaged, untracked)",
        short_desc: "Working changes",
    },
    SlashCommand {
        id: SlashCommandId::Branches,
        name: "/branches",
        description: "Browse and switch branches (when clean)",
        short_desc: "Branches",
    },
    SlashCommand {
        id: SlashCommandId::Fetch,
        name: "/fetch",
        description: "Fetch updates from remote (when clean)",
        short_desc: "Fetch remote",
    },
    SlashCommand {
        id: SlashCommandId::Pull,
        name: "/pull",
        description: "Pull current branch using configured strategy (when clean)",
        short_desc: "Pull branch",
    },
    SlashCommand {
        id: SlashCommandId::Prs,
        name: "/prs",
        description: "Browse open pull requests via gh/az (read-only)",
        short_desc: "Pull requests",
    },
    SlashCommand {
        id: SlashCommandId::Explore,
        name: "/explore",
        description: "Browse folder files as a colored tree",
        short_desc: "File explorer",
    },
    SlashCommand {
        id: SlashCommandId::Web,
        name: "/web",
        description: "Start read-only browser UI (/web [port])",
        short_desc: "Web UI",
    },
    SlashCommand {
        id: SlashCommandId::Qr,
        name: "/qr",
        description: "Show QR code for the running web UI URL",
        short_desc: "Web QR code",
    },
    SlashCommand {
        id: SlashCommandId::Clear,
        name: "/clear",
        description: "Clear shell output stream",
        short_desc: "Clear output",
    },
    SlashCommand {
        id: SlashCommandId::Help,
        name: "/help",
        description: "Show keyboard, mouse & shortcut guide",
        short_desc: "Shortcuts",
    },
    SlashCommand {
        id: SlashCommandId::Quit,
        name: "/quit",
        description: "Exit gitx",
        short_desc: "Exit",
    },
];

/// Returns matching slash commands if `prompt` is an active slash query (starts with `/` and
/// contains no whitespace yet). Prefix matches on command name rank first, then substring matches.
pub fn filter_commands(prompt: &str) -> Vec<&'static SlashCommand> {
    let trimmed_start = prompt.trim_start();
    if !trimmed_start.starts_with('/') || trimmed_start.contains(char::is_whitespace) {
        return Vec::new();
    }

    let query = trimmed_start.to_ascii_lowercase();
    if query == "/" {
        return SLASH_COMMANDS.iter().collect();
    }

    let needle = query.trim_start_matches('/');
    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    let mut substring = Vec::new();

    for cmd in SLASH_COMMANDS {
        let name_body = cmd.name.trim_start_matches('/');
        if name_body == needle {
            exact.push(cmd);
        } else if name_body.starts_with(needle) {
            prefix.push(cmd);
        } else if name_body.contains(needle)
            || cmd.description.to_ascii_lowercase().contains(needle)
        {
            substring.push(cmd);
        }
    }

    exact.extend(prefix);
    exact.extend(substring);
    exact
}

pub fn match_exact_command(input: &str) -> Option<&'static SlashCommand> {
    let normalized = input.trim().to_ascii_lowercase();
    SLASH_COMMANDS.iter().find(|cmd| cmd.name == normalized)
}
