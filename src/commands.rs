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
    pub requires_repo: bool,
}

pub const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        id: SlashCommandId::Commits,
        name: "/commits",
        description: "Browse repository commit history",
        short_desc: "Commit history",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Tree,
        name: "/tree",
        description: "Visual Git commit graph & branches",
        short_desc: "Commit graph",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Changes,
        name: "/changes",
        description: "Working tree changes (staged, unstaged, untracked)",
        short_desc: "Working changes",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Branches,
        name: "/branches",
        description: "Browse and switch branches (when clean)",
        short_desc: "Branches",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Fetch,
        name: "/fetch",
        description: "Fetch updates from remote (when clean)",
        short_desc: "Fetch remote",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Pull,
        name: "/pull",
        description: "Pull current branch using configured strategy (when clean)",
        short_desc: "Pull branch",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Prs,
        name: "/prs",
        description: "Browse open pull requests via gh/az (read-only)",
        short_desc: "Pull requests",
        requires_repo: true,
    },
    SlashCommand {
        id: SlashCommandId::Explore,
        name: "/explore",
        description: "Browse folder files as a colored tree",
        short_desc: "File explorer",
        requires_repo: false,
    },
    SlashCommand {
        id: SlashCommandId::Web,
        name: "/web",
        description: "Start read-only browser UI (/web [port])",
        short_desc: "Web UI",
        requires_repo: false,
    },
    SlashCommand {
        id: SlashCommandId::Clear,
        name: "/clear",
        description: "Clear shell output stream",
        short_desc: "Clear output",
        requires_repo: false,
    },
    SlashCommand {
        id: SlashCommandId::Help,
        name: "/help",
        description: "Show keyboard, mouse & shortcut guide",
        short_desc: "Shortcuts",
        requires_repo: false,
    },
    SlashCommand {
        id: SlashCommandId::Quit,
        name: "/quit",
        description: "Exit gitx",
        short_desc: "Exit",
        requires_repo: false,
    },
];

/// Returns matching slash commands if `prompt` is an active slash query (starts with `/` and
/// contains no whitespace yet). Prefix matches on command name rank first, then substring matches.
pub fn filter_commands(prompt: &str) -> Vec<&'static SlashCommand> {
    filter_commands_for_context(prompt, true)
}

/// Returns matching slash commands filtered for whether the active directory is inside a Git repo.
pub fn filter_commands_for_context(prompt: &str, in_repo: bool) -> Vec<&'static SlashCommand> {
    let trimmed_start = prompt.trim_start();
    if !trimmed_start.starts_with('/') || trimmed_start.contains(char::is_whitespace) {
        return Vec::new();
    }

    let eligible = |cmd: &&SlashCommand| in_repo || !cmd.requires_repo;

    let query = trimmed_start.to_ascii_lowercase();
    if query == "/" {
        return SLASH_COMMANDS.iter().filter(eligible).collect();
    }

    let needle = query.trim_start_matches('/');
    let mut exact = Vec::new();
    let mut prefix = Vec::new();
    let mut substring = Vec::new();

    for cmd in SLASH_COMMANDS.iter().filter(eligible) {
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
