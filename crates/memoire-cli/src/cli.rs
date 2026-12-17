//! The command tree. Parsing validates names and durations so a command
//! that reaches the network is well formed.
use crate::duration::parse_seconds;
use clap::{Args, Parser, Subcommand};
use memoire_api::graph::{
    DEFAULT_BUDGET, DEFAULT_EXPLAIN_DEPTH, DEFAULT_PATH_DEPTH, DEFAULT_PENDING_LIMIT,
    DEFAULT_QUERY_DEPTH, DEFAULT_SEEDS, LinkInput, MAX_BUDGET, MAX_DEPTH, MAX_PATH_DEPTH,
    MAX_PENDING_LIMIT, MAX_SEEDS, MODEL_RELATIONS, ModelLink,
};
use memoire_memory::{graph, model};
use std::path::PathBuf;

/// Create, query and share SQLite databases through a memoire gateway.
#[derive(Debug, Parser)]
#[command(name = "memoire", version, about)]
pub struct Cli {
    /// Print JSON instead of a table, for scripts and agents.
    #[arg(long, global = true)]
    pub json: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check an API key against a gateway, then store both in
    /// ~/.config/memoire/credentials.json with mode 0600. The key comes from
    /// --key-file, else MEMOIRE_API_KEY, else standard input (a prompt
    /// without echo on a terminal); never from an argument.
    Login {
        /// HTTPS gateway URL. HTTP is allowed only on loopback.
        #[arg(long, value_name = "URL")]
        server: String,
        /// Read the API key from this file instead.
        #[arg(long, value_name = "FILE")]
        key_file: Option<PathBuf>,
    },
    /// Show the caller and its team.
    Whoami,
    /// Manage databases.
    #[command(subcommand)]
    Db(DbCommand),
    /// Run one SQL statement in read mode, or on the writer with --write.
    Query(QueryArgs),
    /// Open an interactive SQL shell. Statements end with `;`; `.help`
    /// lists the dot commands. Reading a script from standard input, it
    /// stops at the first error.
    Shell {
        #[arg(value_parser = database_name)]
        db: String,
        /// Start on the writer connection (`.mode write` in the shell).
        #[arg(long)]
        write: bool,
    },
    /// Download a consistent copy of a database.
    Export {
        #[arg(value_parser = database_name)]
        db: String,
        #[arg(short, long, value_name = "FILE")]
        output: PathBuf,
    },
    /// Load a SQLite file into an empty database.
    Import {
        #[arg(value_parser = database_name)]
        db: String,
        file: PathBuf,
    },
    /// List or restore snapshots of a persistent database.
    #[command(subcommand)]
    Snapshots(SnapshotsCommand),
    /// Manage machine API keys.
    #[command(subcommand)]
    Keys(KeysCommand),
    /// A shared memory for agents, stored as versioned SQL in a database.
    Memory(Box<MemoryArgs>),
    /// Install the memoire skill for coding agents.
    #[command(subcommand)]
    Skill(SkillCommand),
}

#[derive(Debug, Subcommand)]
pub enum DbCommand {
    /// Create a database: burstable by default.
    Create(CreateArgs),
    /// List the team's databases.
    Ls {
        /// Include expired databases.
        #[arg(long)]
        all: bool,
    },
    /// Show one database.
    Info {
        #[arg(value_parser = database_name)]
        name: String,
    },
    /// Delete a database and its file.
    Rm {
        #[arg(value_parser = database_name)]
        name: String,
    },
    /// Restart a burstable database's idle clock, optionally with a new TTL.
    Extend {
        #[arg(value_parser = database_name)]
        name: String,
        #[arg(long, value_name = "DURATION", value_parser = parse_seconds)]
        ttl: Option<u64>,
    },
}

#[derive(Debug, Args)]
pub struct CreateArgs {
    #[arg(value_parser = database_name)]
    pub name: String,
    /// Scratch database that expires when idle (the default).
    #[arg(long, conflicts_with = "persistent")]
    pub burstable: bool,
    /// Idle TTL of a burstable database, such as 24h (the default) or 30m.
    #[arg(long, value_name = "DURATION", value_parser = parse_seconds, conflicts_with = "persistent")]
    pub ttl: Option<u64>,
    /// Database that lives until deleted, with snapshots.
    #[arg(long)]
    pub persistent: bool,
}

impl CreateArgs {
    pub fn kind(&self) -> memoire_api::DatabaseKind {
        if self.persistent {
            memoire_api::DatabaseKind::Persistent
        } else {
            memoire_api::DatabaseKind::Burstable
        }
    }
}

#[derive(Debug, Args)]
pub struct QueryArgs {
    #[arg(value_parser = database_name)]
    pub db: String,
    pub sql: String,
    /// A positional parameter, repeatable. Parsed as JSON when it is valid
    /// JSON (`42`, `"text"`, `null`), else bound as text.
    #[arg(short = 'p', long = "param", value_name = "VALUE")]
    pub params: Vec<String>,
    /// Run on the writer connection.
    #[arg(long)]
    pub write: bool,
}

impl QueryArgs {
    pub fn mode(&self) -> memoire_api::QueryMode {
        if self.write {
            memoire_api::QueryMode::Write
        } else {
            memoire_api::QueryMode::Read
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum SnapshotsCommand {
    /// List a persistent database's snapshots, newest first.
    Ls {
        #[arg(value_parser = database_name)]
        db: String,
    },
    /// Replace a persistent database with one of its snapshots, after
    /// taking a `pre_restore` snapshot of the current contents.
    Restore {
        #[arg(value_parser = database_name)]
        db: String,
        /// The snapshot id (`snap_…`).
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum KeysCommand {
    /// Create a machine (service account) and an API key for it. Signs in
    /// with the member's email and password, read from the terminal.
    /// Permissions apply across the team, including every store and scope.
    Create {
        #[arg(long, value_name = "MACHINE")]
        name: String,
        /// The team (`org_…`); defaults to the login key's team.
        #[arg(long, value_name = "TEAM")]
        team: Option<String>,
        /// Key lifetime, at most 365d.
        #[arg(long, value_name = "DURATION", value_parser = key_lifetime, default_value = "90d")]
        expires: u64,
        /// Grant only `memoire.databases.read` (with `--memory`, only
        /// `memoire.memory.read`).
        #[arg(long)]
        read_only: bool,
        /// Allow memory operations across all team stores, including
        /// memory export. Exclude SQL and database management.
        #[arg(long)]
        memory: bool,
    },
}

#[derive(Debug, Args)]
pub struct MemoryArgs {
    /// The memory database. Defaults to MEMOIRE_MEMORY_DB, then memory.
    #[arg(long, global = true, value_name = "NAME", value_parser = database_name)]
    pub db: Option<String>,
    /// Who is writing, such as the model. Defaults to MEMOIRE_AGENT.
    #[arg(long, global = true, value_name = "NAME", value_parser = model::parse_agent)]
    pub agent: Option<String>,
    /// The agent's session or run; a confirmation counts only from another
    /// principal or session than the text's author. Defaults to MEMOIRE_SESSION.
    #[arg(long, global = true, value_name = "ID", value_parser = model::parse_session)]
    pub session: Option<String>,
    #[command(subcommand)]
    pub command: MemoryCommand,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
}

#[derive(Debug, Args)]
pub struct BenchmarkArgs {
    /// Simulated host identity.
    #[arg(long, value_enum, default_value = "codex")]
    pub provider: Provider,
    /// Count o200k_base tokens locally instead of Unicode characters.
    #[arg(long)]
    pub tokens: bool,
    /// Read the configured store with fixed queries from this Git checkout.
    #[arg(long)]
    pub live: bool,
}

#[derive(Debug, Subcommand)]
pub enum MemoryCommand {
    /// Read one host hook event from standard input and print additional context, if any.
    Context {
        /// Host sending the event.
        #[arg(long, value_enum)]
        provider: Provider,
    },
    /// Replay a session and compare context costs and coverage. Offline by default.
    Benchmark(BenchmarkArgs),
    /// Create the database (persistent by default) and the store's tables,
    /// or bring an existing store to this version. Safe to repeat.
    Init(MemoryInitArgs),
    /// Record a new memory.
    Remember(RememberArgs),
    /// Show one memory, its confirmations and disputes.
    Show {
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        /// Every revision too, oldest first.
        #[arg(long)]
        history: bool,
    },
    /// Write a new revision of a memory: only the given fields change.
    Revise(ReviseArgs),
    /// Search memories, best first; without QUERY, the newest.
    Recall(RecallArgs),
    /// Confirm a memory's current text, with what checked it. Only counts
    /// from another principal or session than the text's author.
    Confirm {
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        /// What checked it: a command, a run, a path. Repeatable.
        #[arg(long, value_name = "TEXT", required = true)]
        evidence: Vec<String>,
        /// The revision you read (recall and show print `rev`). Refused
        /// when the text changed after it; default: the current one.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(i64).range(1..))]
        rev: Option<i64>,
    },
    /// Dispute a memory: it stays in recall, flagged, until resolved.
    Dispute {
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        #[arg(long)]
        reason: String,
        /// Repeatable.
        #[arg(long, value_name = "TEXT")]
        evidence: Vec<String>,
        /// The revision you read (recall and show print `rev`). Refused
        /// when the text changed after it; default: the current one.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(i64).range(1..))]
        rev: Option<i64>,
    },
    /// Close every open dispute of a memory.
    Resolve {
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        #[arg(long)]
        reason: String,
    },
    /// Replace a memory by another; the old one leaves recall.
    Supersede {
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        /// The memory that replaces it.
        #[arg(long, value_name = "NEW_ID", value_parser = model::parse_memory_id)]
        by: String,
        #[arg(long)]
        reason: String,
    },
    /// Forget a memory: a tombstone that recall hides. With --purge, erase
    /// it and its history, for a leak.
    Forget {
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        /// Why. Kept in the history, except with --purge, where it is
        /// checked but not stored.
        #[arg(long)]
        reason: String,
        /// Delete every row about it instead of keeping a tombstone, and
        /// what other memories' revisions and events say about linking to
        /// it. One `purge` event stays, without the reason.
        #[arg(long)]
        purge: bool,
    },
    /// What happened in the store, newest first.
    Log(LogArgs),
    /// Write the memories to a JSON Lines file, one memory per line.
    Export {
        /// Only this scope; repeatable.
        #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope)]
        scopes: Vec<String>,
        #[arg(short, long, value_name = "FILE")]
        output: PathBuf,
    },
    /// Declare a link from a memory to another memory or to a node of the
    /// graph. Linking the same pair with the same relation again replaces
    /// the note.
    Link {
        /// The memory the link starts from.
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        /// A memory id, or a node: `tag:…`, `ref:…`, `ent:…` or
        /// `g:<graph>:…`.
        #[arg(value_parser = node_id)]
        to: String,
        /// How they relate, such as depends_on: a lowercase letter, then
        /// lowercase letters, digits, `_` or `-`, at most 48 characters.
        #[arg(long, value_name = "RELATION", value_parser = graph::parse_relation)]
        relation: String,
        /// Why, in one line of at most 240 characters.
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
    },
    /// Remove the links declared from a memory to TO. Links a memory's own
    /// fields, a model or an import made stay.
    Unlink {
        /// The memory the links start from.
        #[arg(value_parser = model::parse_memory_id)]
        id: String,
        /// A memory id or a node id.
        #[arg(value_parser = node_id)]
        to: String,
        /// Only the link of this relation; default: every declared link to
        /// TO.
        #[arg(long, value_name = "RELATION", value_parser = graph::parse_relation)]
        relation: Option<String>,
    },
    /// Read and feed the graph of what the memories link to: each other,
    /// their tags, what they cite, what they are about, and graphs
    /// imported from graphify.
    #[command(subcommand)]
    Graph(GraphCommand),
}

#[derive(Debug, Subcommand)]
pub enum GraphCommand {
    /// What the graph holds: memories, nodes, edges by origin and the
    /// imported graphs.
    Status,
    /// Find the memories and nodes the words of QUERY match, then read
    /// what they link to: ids and titles within a token budget, never a
    /// body.
    Query(GraphQueryArgs),
    /// Read one node and what it links to.
    Explain {
        /// A memory id, a node id, or words of a node's label.
        node: String,
        /// Hops out from the node, 1 to 4.
        #[arg(long, value_name = "N", default_value_t = DEFAULT_EXPLAIN_DEPTH, value_parser = clap::value_parser!(i64).range(1..=MAX_DEPTH))]
        depth: i64,
        /// Estimated tokens the answer may cost, at most 50000.
        #[arg(long, value_name = "N", default_value_t = DEFAULT_BUDGET, value_parser = clap::value_parser!(i64).range(1..=MAX_BUDGET))]
        budget: i64,
    },
    /// The fewest hops from one node to another. A shared tag is not a
    /// path.
    Path {
        /// A memory id, a node id, or words of a node's label.
        from: String,
        /// A memory id, a node id, or words of a node's label.
        to: String,
        /// Hops to look through, 1 to 8.
        #[arg(long, value_name = "N", default_value_t = DEFAULT_PATH_DEPTH, value_parser = clap::value_parser!(i64).range(1..=MAX_PATH_DEPTH))]
        max_depth: i64,
    },
    /// Load a graphify `graph.json` beside the memories, in place of the
    /// graph of that name. Memories that cite a file of the graph get
    /// linked to it.
    Import {
        /// The `graph.json` graphify wrote.
        file: PathBuf,
        /// The graph's name in the store. Default: the repository's name,
        /// from the git checkout's project scope.
        #[arg(long = "as", value_name = "NAME", value_parser = graph::parse_graph)]
        name: Option<String>,
        /// A directory to put before every node's source file. graphify
        /// drops the directory all the files share, and memories cite
        /// paths from the repository's root. Default: found by looking
        /// for the files around FILE; `--prefix ""` puts none.
        #[arg(long, value_name = "PATH", value_parser = crate::memory::graphify::parse_prefix)]
        prefix: Option<String>,
        /// The scope the graph is of: only that scope's memories get
        /// linked to its files, since a path names another file in every
        /// repository. Default: the git checkout's project scope; outside
        /// a checkout, none.
        #[arg(long, value_name = "SCOPE", value_parser = model::parse_scope, conflicts_with = "any_scope")]
        scope: Option<String>,
        /// Import the graph for no scope: the memories of every scope get
        /// linked to its files.
        #[arg(long)]
        any_scope: bool,
        /// Take the name over from a graph imported for another scope,
        /// which is refused otherwise. The links memories declared to
        /// that graph's nodes are deleted: they spoke of another
        /// project's code.
        #[arg(long)]
        replace: bool,
    },
    /// Remove an imported graph and the links to it.
    Remove {
        /// The graph's name, as `graph status` lists it.
        #[arg(value_parser = graph::parse_graph)]
        name: String,
    },
    /// Write the memories and the graph as a graphify `graph.json`.
    Export {
        /// Only the memories of this scope; repeatable.
        #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope)]
        scopes: Vec<String>,
        /// Where to write it; a file that is there is replaced.
        #[arg(short, long, value_name = "FILE")]
        output: PathBuf,
    },
    /// Compute again the links every memory's own fields give: the ids
    /// its text names, its evidence, its tags.
    Rebuild,
    /// List the memories no model has read at their current text, oldest
    /// first, each with candidate memories to relate it to.
    Pending {
        /// Select pending memories by scope (repeatable, defaults to all).
        /// Candidate titles can come from any scope in the store.
        #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope)]
        scopes: Vec<String>,
        /// At most this many, 1 to 50.
        #[arg(long, value_name = "N", default_value_t = DEFAULT_PENDING_LIMIT, value_parser = clap::value_parser!(i64).range(1..=MAX_PENDING_LIMIT))]
        limit: i64,
    },
    /// Record what a model that read a memory says it is about, in place
    /// of any earlier reading.
    Annotate(AnnotateArgs),
    /// Run a command on each pending memory and record its answer: the
    /// command reads a prompt on standard input and prints one JSON
    /// object.
    Extract(ExtractArgs),
}

#[derive(Debug, Args)]
pub struct GraphQueryArgs {
    /// Words to search for, as for recall.
    pub query: String,
    /// Search this scope; repeatable. Default: the project's and `global`.
    #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope, conflicts_with = "all_scopes")]
    pub scopes: Vec<String>,
    /// Search every scope.
    #[arg(long)]
    pub all_scopes: bool,
    /// Memories to start from, 1 to 20.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_SEEDS, value_parser = clap::value_parser!(i64).range(1..=MAX_SEEDS))]
    pub seeds: i64,
    /// Hops out from them, 1 to 4.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_QUERY_DEPTH, value_parser = clap::value_parser!(i64).range(1..=MAX_DEPTH))]
    pub depth: i64,
    /// Estimated tokens the answer may cost, at most 50000.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_BUDGET, value_parser = clap::value_parser!(i64).range(1..=MAX_BUDGET))]
    pub budget: i64,
}

#[derive(Debug, Args)]
pub struct AnnotateArgs {
    /// The memory that was read.
    #[arg(value_parser = model::parse_memory_id)]
    pub id: String,
    /// The revision the model read (pending prints `rev`). Refused when
    /// the text changed after it.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(i64).range(1..))]
    pub rev: i64,
    /// Something the memory is about, by name. Repeatable; at most 12.
    #[arg(long = "entity", value_name = "NAME")]
    pub entities: Vec<String>,
    /// A link to another memory, with how sure it is from 0 to 1 (0.7
    /// when left out). RELATION is one of depends_on, elaborates,
    /// contradicts, same_topic, example_of, caused_by. Repeatable; at
    /// most 12.
    #[arg(long = "link", value_name = "RELATION=MEM_ID[@SCORE]", value_parser = model_link)]
    pub links: Vec<ModelLink>,
    /// Read the entities and links from FILE instead, one JSON object
    /// `{"entities": ["…"], "links": [{"to": "mem_…", "relation": "…",
    /// "score": 0.8}]}`; `-` reads standard input.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["entities", "links"])]
    pub file: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ExtractArgs {
    /// A trusted command that runs the model through `sh -c`. It gets the
    /// prompt, with the memory, on standard input, never in an argument.
    #[arg(long = "exec", value_name = "CMD", env = "MEMOIRE_EXTRACT_CMD", hide_env_values = true, value_parser = command_line)]
    pub exec: String,
    /// At most this many memories, 1 to 50.
    #[arg(long, value_name = "N", default_value_t = DEFAULT_PENDING_LIMIT, value_parser = clap::value_parser!(i64).range(1..=MAX_PENDING_LIMIT))]
    pub limit: i64,
    /// Select pending memories by scope (repeatable, defaults to all).
    /// The model also sees candidate titles from across the store.
    #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope)]
    pub scopes: Vec<String>,
    /// Seconds one run of the command may take, 1 to 3600. Past it the
    /// command is killed and its memory counts as failed.
    #[arg(long, value_name = "SECONDS", default_value_t = 120, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub timeout: u64,
}

#[derive(Debug, Args)]
pub struct LogArgs {
    /// Only events this recent, such as 24h.
    #[arg(long, value_name = "DURATION", value_parser = parse_seconds, conflicts_with = "unseen")]
    pub since: Option<u64>,
    /// Only events this reader has not seen yet (on a first look, those of
    /// the last 24 hours), then remember them as seen.
    #[arg(long)]
    pub unseen: bool,
    /// Whose cursor `--unseen` follows: a role that runs as many sessions,
    /// such as a nightly reviewer. Without it, the session's, else the
    /// machine's. Ignored without `--unseen`.
    #[arg(long, value_name = "NAME", env = "MEMOIRE_READER")]
    pub reader: Option<String>,
    /// Only events of this scope; repeatable.
    #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope)]
    pub scopes: Vec<String>,
    /// At most this many, 1 to 1000.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(i64).range(1..=1000))]
    pub limit: i64,
}

#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// Write the skill where Claude Code, Codex or another agent loads it.
    Install(SkillInstallArgs),
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("targets").required(true).multiple(true).args(["claude", "codex", "dir"])))]
pub struct SkillInstallArgs {
    /// Into $CLAUDE_CONFIG_DIR/skills, else ~/.claude/skills.
    #[arg(long)]
    pub claude: bool,
    /// Into $CODEX_HOME/skills, else ~/.codex/skills.
    #[arg(long)]
    pub codex: bool,
    /// Into PATH/memoire/SKILL.md.
    #[arg(long, value_name = "PATH")]
    pub dir: Option<PathBuf>,
    /// Replace a different SKILL.md that is already there.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Args)]
pub struct MemoryInitArgs {
    /// Create a scratch database that expires when idle.
    #[arg(long, conflicts_with = "persistent")]
    pub burstable: bool,
    /// Idle TTL of a burstable database, such as 24h.
    #[arg(long, value_name = "DURATION", value_parser = parse_seconds, requires = "burstable")]
    pub ttl: Option<u64>,
    /// Create a database that lives until deleted (the default).
    #[arg(long)]
    pub persistent: bool,
}

#[derive(Debug, Args)]
pub struct RememberArgs {
    /// One line, at most 120 characters.
    #[arg(long)]
    pub title: String,
    /// At most 8 KiB.
    #[arg(long, conflicts_with = "body_file")]
    pub body: Option<String>,
    /// Read the body from FILE; `-` reads standard input.
    #[arg(long, value_name = "FILE")]
    pub body_file: Option<PathBuf>,
    /// Such as fact (the default), decision, procedure, preference, pitfall
    /// or handoff. With --supersedes, the old memory's kind.
    #[arg(long, value_parser = model::parse_kind)]
    pub kind: Option<String>,
    /// Defaults to the git checkout's project scope, else `global`. With
    /// --supersedes, the old memory's scope.
    #[arg(long, value_parser = model::parse_scope)]
    pub scope: Option<String>,
    /// Repeatable; at most 10. With --supersedes, any --tag replaces the
    /// old memory's tags, which it keeps otherwise.
    #[arg(long = "tag", value_name = "TAG", value_parser = model::parse_tag)]
    pub tags: Vec<String>,
    /// Where this comes from: a path, a URL, a command. Repeatable.
    #[arg(long, value_name = "TEXT")]
    pub evidence: Vec<String>,
    /// Record it even when a memory in the scope has a similar title.
    #[arg(long)]
    pub force: bool,
    /// Replace this memory in the same write: it becomes superseded by the
    /// new one. Needs --reason.
    #[arg(long, value_name = "OLD_ID", value_parser = model::parse_memory_id, requires = "reason")]
    pub supersedes: Option<String>,
    /// Why the new memory replaces the old one, for both histories.
    #[arg(long, requires = "supersedes")]
    pub reason: Option<String>,
    /// Declare a link from the new memory, written with it: TO is a memory
    /// id or a node (`tag:…`, `ref:…`, `ent:…`, `g:<graph>:…`). Repeatable;
    /// at most 12.
    #[arg(long = "link", value_name = "RELATION=TO", value_parser = remember_link)]
    pub links: Vec<LinkInput>,
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("fields").required(true).multiple(true).args([
    "title", "body", "body_file", "kind", "scope", "tags", "add_tags", "evidence", "add_evidence",
])))]
pub struct ReviseArgs {
    #[arg(value_parser = model::parse_memory_id)]
    pub id: String,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long, conflicts_with = "body_file")]
    pub body: Option<String>,
    /// Read the body from FILE; `-` reads standard input.
    #[arg(long, value_name = "FILE")]
    pub body_file: Option<PathBuf>,
    #[arg(long, value_parser = model::parse_kind)]
    pub kind: Option<String>,
    #[arg(long, value_parser = model::parse_scope)]
    pub scope: Option<String>,
    /// Replace the tags. Repeatable.
    #[arg(long = "tag", value_name = "TAG", value_parser = model::parse_tag, conflicts_with = "add_tags")]
    pub tags: Vec<String>,
    /// Add a tag. Repeatable.
    #[arg(long = "add-tag", value_name = "TAG", value_parser = model::parse_tag)]
    pub add_tags: Vec<String>,
    /// Replace the evidence. Repeatable.
    #[arg(long, value_name = "TEXT", conflicts_with = "add_evidence")]
    pub evidence: Vec<String>,
    /// Add an evidence item. Repeatable.
    #[arg(long, value_name = "TEXT")]
    pub add_evidence: Vec<String>,
    /// Why, for the history.
    #[arg(long)]
    pub reason: String,
}

#[derive(Debug, Args)]
pub struct RecallArgs {
    /// Words to search for; their order and any operators do not matter.
    pub query: Option<String>,
    /// Search this scope; repeatable. Default: the project's and `global`.
    #[arg(long = "scope", value_name = "SCOPE", value_parser = model::parse_scope, conflicts_with = "all_scopes")]
    pub scopes: Vec<String>,
    /// Search every scope.
    #[arg(long)]
    pub all_scopes: bool,
    /// Only this kind; repeatable, any of them.
    #[arg(long = "kind", value_name = "KIND", value_parser = model::parse_kind)]
    pub kinds: Vec<String>,
    /// Only memories with this tag; repeatable, all of them.
    #[arg(long = "tag", value_name = "TAG", value_parser = model::parse_tag)]
    pub tags: Vec<String>,
    /// Only this status; repeatable. Default: inferred, confirmed, disputed.
    #[arg(long = "status", value_name = "STATUS", value_parser = status())]
    pub statuses: Vec<model::Status>,
    /// At most this many, 1 to 100.
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(i64).range(1..=100))]
    pub limit: i64,
}

/// Identity refuses keys that live longer than 365 days; refusing here
/// keeps a machine from being created without its key.
fn key_lifetime(text: &str) -> Result<u64, String> {
    let seconds = parse_seconds(text)?;
    if seconds > 365 * 86_400 {
        return Err("a key lives at most 365d".into());
    }
    Ok(seconds)
}

/// `--reader` / `MEMOIRE_READER`: the syntax of a tag; `None` when empty,
/// so an exported empty `MEMOIRE_READER` is the same as unset. Checked by
/// `log --unseen`, the only reader of it, not by clap: a bad exported
/// value must not break a plain `log`.
pub fn reader_name(text: &str) -> Result<Option<String>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    model::parse_tag(text).map(Some).map_err(|_| {
        "a reader is 1-48 characters: a lowercase letter or digit, then lowercase letters, digits or . _ -".into()
    })
}

/// A memory id or a node id, normalised.
fn node_id(text: &str) -> Result<String, String> {
    graph::parse_node(text).map(|(_, id)| id)
}

/// The two sides of `RELATION=…`, the relation checked.
fn relation_and_rest<'a>(text: &'a str, form: &str) -> Result<(String, &'a str), String> {
    let (relation, rest) = text
        .split_once('=')
        .ok_or_else(|| format!("a link is {form}"))?;
    Ok((graph::parse_relation(relation)?, rest))
}

/// `remember --link RELATION=TO`.
fn remember_link(text: &str) -> Result<LinkInput, String> {
    let (relation, to) = relation_and_rest(text, "RELATION=TO, such as depends_on=mem_…")?;
    Ok(LinkInput {
        to: node_id(to)?,
        relation,
        note: None,
    })
}

/// `graph annotate --link RELATION=MEM_ID[@SCORE]`.
fn model_link(text: &str) -> Result<ModelLink, String> {
    let (relation, rest) = relation_and_rest(
        text,
        "RELATION=MEM_ID[@SCORE], such as elaborates=mem_…@0.8",
    )?;
    let (to, score) = match rest.rsplit_once('@') {
        Some((to, score)) => {
            let score = score
                .parse::<f64>()
                .ok()
                .filter(|s| (0.0..=1.0).contains(s))
                .ok_or("a score is a number from 0 to 1")?;
            (to, Some(score))
        }
        None => (rest, None),
    };
    if !MODEL_RELATIONS.contains(&relation.as_str()) {
        return Err(format!(
            "a model's relation is one of {}",
            MODEL_RELATIONS.join(", ")
        ));
    }
    Ok(ModelLink {
        to: model::parse_memory_id(to)?,
        relation,
        score,
    })
}

/// `--exec` / `MEMOIRE_EXTRACT_CMD`: a command line that says something.
fn command_line(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("the command is empty".into());
    }
    Ok(text.to_owned())
}

/// The statuses as clap parses `--status`: [`model::Status`] is the
/// engine's, which does not depend on clap.
#[derive(Clone, Copy, clap::ValueEnum)]
enum StatusArg {
    Inferred,
    Confirmed,
    Disputed,
    Superseded,
    Forgotten,
}

/// `--status`.
fn status() -> impl clap::builder::TypedValueParser<Value = model::Status> {
    use clap::builder::TypedValueParser as _;
    clap::builder::EnumValueParser::<StatusArg>::new().map(|status| match status {
        StatusArg::Inferred => model::Status::Inferred,
        StatusArg::Confirmed => model::Status::Confirmed,
        StatusArg::Disputed => model::Status::Disputed,
        StatusArg::Superseded => model::Status::Superseded,
        StatusArg::Forgotten => model::Status::Forgotten,
    })
}

pub(crate) fn database_name(text: &str) -> Result<String, String> {
    if memoire_api::valid_name(text) {
        Ok(text.to_owned())
    } else {
        Err("a database name is 2-63 characters: a lowercase letter, then lowercase letters, digits or '-'".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("memoire").chain(args.iter().copied()))
    }

    #[test]
    fn command_tree_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn create_defaults_to_burstable_with_an_optional_ttl() {
        let Command::Db(DbCommand::Create(args)) =
            parse(&["db", "create", "scratch", "--burstable", "--ttl", "30m"])
                .unwrap()
                .command
        else {
            panic!("db create");
        };
        assert_eq!(args.kind(), memoire_api::DatabaseKind::Burstable);
        assert_eq!(args.ttl, Some(1_800));
        let Command::Db(DbCommand::Create(args)) =
            parse(&["db", "create", "notes", "--persistent"])
                .unwrap()
                .command
        else {
            panic!("db create");
        };
        assert_eq!(args.kind(), memoire_api::DatabaseKind::Persistent);
    }

    #[test]
    fn create_rejects_conflicting_kinds_and_bad_names() {
        assert!(parse(&["db", "create", "x1", "--burstable", "--persistent"]).is_err());
        assert!(parse(&["db", "create", "x1", "--persistent", "--ttl", "1h"]).is_err());
        assert!(parse(&["db", "create", "Bad_Name"]).is_err());
        assert!(parse(&["db", "create", "x1", "--ttl", "soon"]).is_err());
    }

    #[test]
    fn query_collects_params_and_global_json() {
        let cli = parse(&[
            "query",
            "scratch",
            "select ?, ?",
            "-p",
            "1",
            "-p",
            "a",
            "--json",
        ])
        .unwrap();
        assert!(cli.json);
        let Command::Query(args) = cli.command else {
            panic!("query");
        };
        assert_eq!(args.params, ["1", "a"]);
        assert!(!args.write);
    }

    #[test]
    fn keys_create_defaults_to_ninety_days() {
        let Command::Keys(KeysCommand::Create {
            expires,
            read_only,
            team,
            ..
        }) = parse(&["keys", "create", "--name", "ci"]).unwrap().command
        else {
            panic!("keys create");
        };
        assert_eq!(expires, 90 * 86_400);
        assert!(!read_only);
        assert_eq!(team, None);
    }

    #[test]
    fn keys_live_at_most_a_year() {
        assert!(parse(&["keys", "create", "--name", "ci", "--expires", "365d"]).is_ok());
        assert!(parse(&["keys", "create", "--name", "ci", "--expires", "366d"]).is_err());
    }

    fn memory(args: &[&str]) -> Result<MemoryArgs, clap::Error> {
        let mut all = vec!["memory"];
        all.extend_from_slice(args);
        match parse(&all)?.command {
            Command::Memory(args) => Ok(*args),
            other => panic!("{other:?}"),
        }
    }

    const ID: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";

    #[test]
    fn memory_options_default_and_go_anywhere() {
        let args = memory(&["recall"]).unwrap();
        assert_eq!(args.db, None); // The store resolves the environment and default.
        assert_eq!((args.agent, args.session), (None, None));
        let MemoryCommand::Recall(recall) = args.command else {
            panic!("recall");
        };
        assert_eq!(recall.limit, 10);
        assert!(recall.query.is_none() && recall.statuses.is_empty());
        let args = memory(&[
            "show",
            ID,
            "--db",
            "notes",
            "--agent",
            "a1",
            "--session",
            "s1",
        ])
        .unwrap();
        assert_eq!(args.db.as_deref(), Some("notes"));
        assert_eq!(args.agent.as_deref(), Some("a1"));
        assert_eq!(args.session.as_deref(), Some("s1"));
        assert!(memory(&["--db", "Bad_Name", "recall"]).is_err());
        assert!(memory(&["--agent", &"a".repeat(65), "recall"]).is_err());
        assert!(memory(&["--session", "s\u{7}", "recall"]).is_err());
    }

    #[test]
    fn memory_ids_are_checked_and_normalised() {
        let lower = format!("mem_{}", ID[4..].to_ascii_lowercase());
        let MemoryCommand::Show { id, history } =
            memory(&["show", &lower, "--history"]).unwrap().command
        else {
            panic!("show");
        };
        assert_eq!(id, ID);
        assert!(history);
        for bad in [
            "mem_x",
            "01JD0Q7ZQ5Y8W1N3K4M5P6R7S8",
            "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7SU",
        ] {
            assert!(memory(&["show", bad]).is_err(), "{bad}");
        }
    }

    #[test]
    fn remember_validates_fields_at_parse_time() {
        let MemoryCommand::Remember(args) = memory(&[
            "remember",
            "--title",
            "t",
            "--tag",
            "deploy",
            "--tag",
            "ci",
            "--evidence",
            "e",
        ])
        .unwrap()
        .command
        else {
            panic!("remember");
        };
        // No --kind is visible as such; the verb applies the default.
        assert_eq!(args.kind, None);
        assert_eq!(args.tags, ["deploy", "ci"]);
        assert_eq!(args.scope, None);
        assert!(!args.force);
        assert_eq!((args.supersedes, args.reason), (None, None));
        assert!(memory(&["remember"]).is_err());
        for bad in [
            &["--kind", "F"][..],
            &["--scope", "Project:x"],
            &["--tag", "No Tag"],
            &["--body", "b", "--body-file", "f"],
        ] {
            let mut args = vec!["remember", "--title", "t"];
            args.extend_from_slice(bad);
            assert!(memory(&args).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn remember_supersedes_needs_a_reason_and_the_reason_an_old_id() {
        let lower = format!("mem_{}", ID[4..].to_ascii_lowercase());
        let MemoryCommand::Remember(args) = memory(&[
            "remember",
            "--title",
            "t",
            "--supersedes",
            &lower,
            "--reason",
            "newer",
            "--force",
        ])
        .unwrap()
        .command
        else {
            panic!("remember");
        };
        assert_eq!(args.supersedes.as_deref(), Some(ID));
        assert_eq!(args.reason.as_deref(), Some("newer"));
        assert!(args.force);
        assert_eq!(args.kind, None);
        for bad in [
            &["--supersedes", ID][..],
            &["--reason", "newer"],
            &["--supersedes", "mem_x", "--reason", "newer"],
        ] {
            let mut args = vec!["remember", "--title", "t"];
            args.extend_from_slice(bad);
            assert!(memory(&args).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn revise_needs_a_field_and_a_reason() {
        assert!(memory(&["revise", ID, "--title", "t", "--reason", "r"]).is_ok());
        assert!(memory(&["revise", ID, "--add-tag", "x", "--reason", "r"]).is_ok());
        assert!(memory(&["revise", ID, "--reason", "r"]).is_err());
        assert!(memory(&["revise", ID, "--title", "t"]).is_err());
        assert!(
            memory(&[
                "revise",
                ID,
                "--tag",
                "a",
                "--add-tag",
                "b",
                "--reason",
                "r"
            ])
            .is_err()
        );
        assert!(
            memory(&[
                "revise",
                ID,
                "--evidence",
                "a",
                "--add-evidence",
                "b",
                "--reason",
                "r"
            ])
            .is_err()
        );
    }

    #[test]
    fn recall_limits_and_scopes() {
        let MemoryCommand::Recall(args) = memory(&[
            "recall",
            "vpn",
            "--scope",
            "global",
            "--scope",
            "run:1",
            "--status",
            "superseded",
            "--kind",
            "fact",
            "--limit",
            "100",
        ])
        .unwrap()
        .command
        else {
            panic!("recall");
        };
        assert_eq!(args.query.as_deref(), Some("vpn"));
        assert_eq!(args.scopes, ["global", "run:1"]);
        assert_eq!(args.statuses, [model::Status::Superseded]);
        assert_eq!(args.limit, 100);
        assert!(memory(&["recall", "--limit", "0"]).is_err());
        assert!(memory(&["recall", "--limit", "101"]).is_err());
        assert!(memory(&["recall", "--all-scopes", "--scope", "global"]).is_err());
        assert!(memory(&["recall", "--status", "gone"]).is_err());
    }

    #[test]
    fn memory_init_kinds() {
        let MemoryCommand::Init(args) = memory(&["init", "--burstable", "--ttl", "2h"])
            .unwrap()
            .command
        else {
            panic!("init");
        };
        assert!(args.burstable && !args.persistent);
        assert_eq!(args.ttl, Some(7_200));
        assert!(memory(&["init", "--ttl", "2h"]).is_err());
        assert!(memory(&["init", "--burstable", "--persistent"]).is_err());
    }

    #[test]
    fn confirm_needs_evidence_and_dispute_a_reason() {
        let MemoryCommand::Confirm { id, evidence, rev } =
            memory(&["confirm", ID, "--evidence", "ran it", "--evidence", "ci"])
                .unwrap()
                .command
        else {
            panic!("confirm");
        };
        assert_eq!(id, ID);
        assert_eq!(evidence, ["ran it", "ci"]);
        assert_eq!(rev, None);
        let MemoryCommand::Confirm { rev, .. } =
            memory(&["confirm", ID, "--evidence", "e", "--rev", "3"])
                .unwrap()
                .command
        else {
            panic!("confirm");
        };
        assert_eq!(rev, Some(3));
        let MemoryCommand::Dispute { rev, .. } =
            memory(&["dispute", ID, "--reason", "r", "--rev", "1"])
                .unwrap()
                .command
        else {
            panic!("dispute");
        };
        assert_eq!(rev, Some(1));
        for bad in ["0", "-1", "two"] {
            assert!(
                memory(&["confirm", ID, "--evidence", "e", "--rev", bad]).is_err(),
                "{bad}"
            );
            assert!(
                memory(&["dispute", ID, "--reason", "r", "--rev", bad]).is_err(),
                "{bad}"
            );
        }
        assert!(memory(&["confirm", ID]).is_err());
        assert!(memory(&["dispute", ID, "--evidence", "e"]).is_err());
        let MemoryCommand::Dispute { evidence, .. } = memory(&["dispute", ID, "--reason", "wrong"])
            .unwrap()
            .command
        else {
            panic!("dispute");
        };
        assert!(evidence.is_empty());
        assert!(memory(&["resolve", ID]).is_err());
        assert!(memory(&["resolve", ID, "--reason", "fixed"]).is_ok());
    }

    #[test]
    fn supersede_and_forget_take_ids_and_a_reason() {
        let other = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S9";
        let lower = format!("mem_{}", other[4..].to_ascii_lowercase());
        let MemoryCommand::Supersede { by, .. } =
            memory(&["supersede", ID, "--by", &lower, "--reason", "newer"])
                .unwrap()
                .command
        else {
            panic!("supersede");
        };
        assert_eq!(by, other);
        assert!(memory(&["supersede", ID, "--by", "mem_x", "--reason", "r"]).is_err());
        assert!(memory(&["supersede", ID, "--reason", "r"]).is_err());
        let MemoryCommand::Forget { purge, .. } =
            memory(&["forget", ID, "--reason", "leak", "--purge"])
                .unwrap()
                .command
        else {
            panic!("forget");
        };
        assert!(purge);
        assert!(memory(&["forget", ID]).is_err());
    }

    #[test]
    fn log_and_export_options() {
        let MemoryCommand::Log(args) = memory(&["log"]).unwrap().command else {
            panic!("log");
        };
        assert_eq!((args.limit, args.since, args.unseen), (50, None, false));
        assert_eq!(args.reader, None);
        let MemoryCommand::Log(args) = memory(&[
            "log", "--since", "24h", "--scope", "global", "--limit", "1000",
        ])
        .unwrap()
        .command
        else {
            panic!("log");
        };
        assert_eq!(args.since, Some(86_400));
        assert_eq!(args.scopes, ["global"]);
        assert!(memory(&["log", "--since", "1h", "--unseen"]).is_err());
        assert!(memory(&["log", "--limit", "1001"]).is_err());
        assert!(memory(&["log", "--limit", "0"]).is_err());
        let MemoryCommand::Log(args) = memory(&["log", "--unseen", "--reader", "nightly.review-2"])
            .unwrap()
            .command
        else {
            panic!("log");
        };
        assert!(args.unseen);
        assert_eq!(args.reader.as_deref(), Some("nightly.review-2"));
        // Only --unseen reads it, but it does not refuse a fixed window.
        let MemoryCommand::Log(args) = memory(&["log", "--since", "24h", "--reader", "nightly"])
            .unwrap()
            .command
        else {
            panic!("log");
        };
        assert_eq!(
            (args.since, args.reader.as_deref()),
            (Some(86_400), Some("nightly"))
        );
        assert_eq!(reader_name(""), Ok(None));
        assert_eq!(reader_name(&"n".repeat(48)), Ok(Some("n".repeat(48))));
        for bad in ["Nightly", "-x", "night ly", &"n".repeat(49)] {
            let error = reader_name(bad).unwrap_err();
            assert!(error.contains("a reader is"), "{bad}: {error}");
            // clap takes it: only `log --unseen` reads and checks it.
            assert!(
                memory(&["log", &format!("--reader={bad}")]).is_ok(),
                "{bad}"
            );
        }
        assert!(memory(&["recall", "--reader", "nightly"]).is_err());
        let MemoryCommand::Export { output, scopes } =
            memory(&["export", "-o", "out.jsonl", "--scope", "run:1"])
                .unwrap()
                .command
        else {
            panic!("export");
        };
        assert_eq!(output, PathBuf::from("out.jsonl"));
        assert_eq!(scopes, ["run:1"]);
        assert!(memory(&["export"]).is_err());
    }

    #[test]
    fn remember_takes_links_as_relation_and_end() {
        let lower = format!("mem_{}", ID[4..].to_ascii_lowercase());
        let MemoryCommand::Remember(args) = memory(&[
            "remember",
            "--title",
            "t",
            "--link",
            &format!("depends_on={lower}"),
            "--link",
            "about=ref:docs/a=b.md",
        ])
        .unwrap()
        .command
        else {
            panic!("remember");
        };
        // The id is normalised; only the first `=` separates.
        assert_eq!(
            args.links,
            [
                LinkInput {
                    to: ID.into(),
                    relation: "depends_on".into(),
                    note: None,
                },
                LinkInput {
                    to: "ref:docs/a=b.md".into(),
                    relation: "about".into(),
                    note: None,
                },
            ]
        );
        for bad in [
            "about",
            "=tag:x",
            "About=tag:x",
            "about=",
            "about=x",
            "about=mem_x",
        ] {
            assert!(
                memory(&["remember", "--title", "t", "--link", bad]).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn link_and_unlink_take_a_memory_and_a_node() {
        let MemoryCommand::Link {
            id,
            to,
            relation,
            note,
        } = memory(&["link", ID, "tag:deploy", "--relation", "about"])
            .unwrap()
            .command
        else {
            panic!("link");
        };
        assert_eq!(
            (id.as_str(), to.as_str(), relation.as_str(), note),
            (ID, "tag:deploy", "about", None)
        );
        let lower = format!("mem_{}", ID[4..].to_ascii_lowercase());
        let MemoryCommand::Unlink { to, relation, .. } =
            memory(&["unlink", ID, &lower]).unwrap().command
        else {
            panic!("unlink");
        };
        assert_eq!((to.as_str(), relation), (ID, None));
        assert!(memory(&["unlink", ID, "g:app:purge", "--relation", "calls"]).is_ok());
        for bad in [
            &["link", ID, "tag:deploy"][..],
            &["link", ID, "deploy", "--relation", "about"],
            &["link", ID, "tag:deploy", "--relation", "Is About"],
            &["link", "mem_x", "tag:deploy", "--relation", "about"],
            &["unlink", ID],
            &["unlink", ID, "tag:Deploy"],
        ] {
            assert!(memory(bad).is_err(), "{bad:?}");
        }
    }

    fn graph(args: &[&str]) -> Result<GraphCommand, clap::Error> {
        let mut all = vec!["graph"];
        all.extend_from_slice(args);
        match memory(&all)?.command {
            MemoryCommand::Graph(command) => Ok(command),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn graph_reads_default_to_the_contract_and_stay_within_it() {
        let GraphCommand::Query(args) = graph(&["query", "what restores"]).unwrap() else {
            panic!("query");
        };
        assert_eq!(args.query, "what restores");
        assert_eq!(
            (args.seeds, args.depth, args.budget),
            (DEFAULT_SEEDS, DEFAULT_QUERY_DEPTH, DEFAULT_BUDGET)
        );
        assert!(args.scopes.is_empty() && !args.all_scopes);
        let GraphCommand::Explain {
            node,
            depth,
            budget,
        } = graph(&["explain", "the snapshot file"]).unwrap()
        else {
            panic!("explain");
        };
        assert_eq!(
            (node.as_str(), depth, budget),
            ("the snapshot file", DEFAULT_EXPLAIN_DEPTH, DEFAULT_BUDGET)
        );
        let GraphCommand::Path { max_depth, .. } = graph(&["path", ID, "tag:deploy"]).unwrap()
        else {
            panic!("path");
        };
        assert_eq!(max_depth, DEFAULT_PATH_DEPTH);
        let GraphCommand::Pending { scopes, limit } = graph(&["pending"]).unwrap() else {
            panic!("pending");
        };
        assert_eq!((scopes.len(), limit), (0, DEFAULT_PENDING_LIMIT));
        assert!(
            graph(&[
                "query", "x", "--seeds", "20", "--depth", "4", "--budget", "50000"
            ])
            .is_ok()
        );
        assert!(graph(&["path", ID, ID, "--max-depth", "8"]).is_ok());
        assert!(graph(&["pending", "--limit", "50", "--scope", "run:1"]).is_ok());
        for bad in [
            &["query"][..],
            &["query", "x", "--seeds", "21"],
            &["query", "x", "--depth", "5"],
            &["query", "x", "--budget", "0"],
            &["query", "x", "--budget", "50001"],
            &["query", "x", "--all-scopes", "--scope", "global"],
            &["explain"],
            &["explain", "x", "--depth", "0"],
            &["path", ID],
            &["path", ID, ID, "--max-depth", "9"],
            &["pending", "--limit", "51"],
            &["pending", "--scope", "Bad:Scope"],
            &["status", "extra"],
        ] {
            assert!(graph(bad).is_err(), "{bad:?}");
        }
        assert!(matches!(graph(&["status"]).unwrap(), GraphCommand::Status));
        assert!(matches!(
            graph(&["rebuild"]).unwrap(),
            GraphCommand::Rebuild
        ));
    }

    #[test]
    fn graph_import_remove_and_export_name_graphs_and_files() {
        let GraphCommand::Import {
            file,
            name,
            prefix,
            scope,
            any_scope,
            replace,
        } = graph(&["import", "graphify-out/graph.json"]).unwrap()
        else {
            panic!("import");
        };
        assert_eq!(
            (file, name, prefix),
            (PathBuf::from("graphify-out/graph.json"), None, None)
        );
        assert_eq!((scope, any_scope, replace), (None, false, false));
        let GraphCommand::Import { replace, .. } =
            graph(&["import", "graph.json", "--replace"]).unwrap()
        else {
            panic!("import");
        };
        assert!(replace);
        let GraphCommand::Import {
            scope, any_scope, ..
        } = graph(&["import", "graph.json", "--scope", "org:acme"]).unwrap()
        else {
            panic!("import");
        };
        assert_eq!((scope.as_deref(), any_scope), (Some("org:acme"), false));
        assert!(graph(&["import", "graph.json", "--any-scope"]).is_ok());
        for bad in [
            &["--scope", "Bad:Scope"][..],
            &["--any-scope", "--scope", "global"],
        ] {
            let mut args = vec!["import", "graph.json"];
            args.extend_from_slice(bad);
            assert!(graph(&args).is_err(), "{bad:?}");
        }
        // A directory, without the `/` it ends with; empty says none.
        for (given, taken) in [("crates/", "crates"), ("a/b", "a/b"), ("", "")] {
            let GraphCommand::Import { prefix, .. } =
                graph(&["import", "graph.json", "--prefix", given]).unwrap()
            else {
                panic!("import");
            };
            assert_eq!(prefix.as_deref(), Some(taken), "{given:?}");
        }
        assert!(graph(&["import", "graph.json", "--prefix", "a\nb"]).is_err());
        let GraphCommand::Import { name, .. } =
            graph(&["import", "graph.json", "--as", "app.v2"]).unwrap()
        else {
            panic!("import");
        };
        assert_eq!(name.as_deref(), Some("app.v2"));
        let GraphCommand::Export { scopes, output } =
            graph(&["export", "-o", "out.json", "--scope", "global"]).unwrap()
        else {
            panic!("export");
        };
        assert_eq!((scopes.len(), output), (1, PathBuf::from("out.json")));
        assert!(graph(&["remove", "app"]).is_ok());
        for bad in [
            &["import"][..],
            &["import", "graph.json", "--as", "My App"],
            &["remove"],
            &["remove", "App"],
            &["export"],
        ] {
            assert!(graph(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn annotate_takes_flags_or_a_file_and_extract_a_command() {
        let lower = format!("mem_{}", ID[4..].to_ascii_lowercase());
        let GraphCommand::Annotate(args) = graph(&[
            "annotate",
            ID,
            "--rev",
            "2",
            "--entity",
            "Rate Limiter",
            "--link",
            &format!("elaborates={lower}@0.25"),
            "--link",
            &format!("same_topic={ID}"),
        ])
        .unwrap() else {
            panic!("annotate");
        };
        assert_eq!((args.rev, args.file), (2, None));
        assert_eq!(args.entities, ["Rate Limiter"]);
        assert_eq!(
            args.links,
            [
                ModelLink {
                    to: ID.into(),
                    relation: "elaborates".into(),
                    score: Some(0.25),
                },
                ModelLink {
                    to: ID.into(),
                    relation: "same_topic".into(),
                    score: None,
                },
            ]
        );
        let GraphCommand::Annotate(args) =
            graph(&["annotate", ID, "--rev", "1", "--file", "-"]).unwrap()
        else {
            panic!("annotate");
        };
        assert_eq!(args.file, Some(PathBuf::from("-")));
        let link = format!("elaborates={ID}");
        for bad in [
            &["annotate", ID][..],
            &["annotate", ID, "--rev", "0"],
            &["annotate", ID, "--rev", "1", "--file", "-", "--entity", "x"],
            &["annotate", ID, "--rev", "1", "--file", "-", "--link", &link],
            &[
                "annotate",
                ID,
                "--rev",
                "1",
                "--link",
                &format!("refines={ID}"),
            ],
            &["annotate", ID, "--rev", "1", "--link", "elaborates=tag:x"],
            &["annotate", ID, "--rev", "1", "--link", &format!("{link}@2")],
            &[
                "annotate",
                ID,
                "--rev",
                "1",
                "--link",
                &format!("{link}@sure"),
            ],
            &["annotate", ID, "--rev", "1", "--link", ID],
        ] {
            assert!(graph(bad).is_err(), "{bad:?}");
        }

        let GraphCommand::Extract(args) =
            graph(&["extract", "--exec", "llm -m small", "--scope", "global"]).unwrap()
        else {
            panic!("extract");
        };
        assert_eq!(
            (args.exec.as_str(), args.limit, args.scopes.len()),
            ("llm -m small", DEFAULT_PENDING_LIMIT, 1)
        );
        assert_eq!(args.timeout, 120);
        let GraphCommand::Extract(args) =
            graph(&["extract", "--exec", "true", "--timeout", "3600"]).unwrap()
        else {
            panic!("extract");
        };
        assert_eq!(args.timeout, 3_600);
        for bad in ["0", "3601", "soon"] {
            assert!(
                graph(&["extract", "--exec", "true", "--timeout", bad]).is_err(),
                "{bad}"
            );
        }
        assert!(graph(&["extract", "--exec", " "]).is_err());
        assert!(graph(&["extract", "--exec", "true", "--limit", "0"]).is_err());
    }

    #[test]
    fn skill_install_needs_a_target() {
        let Command::Skill(SkillCommand::Install(args)) =
            parse(&["skill", "install", "--claude", "--dir", "x", "--force"])
                .unwrap()
                .command
        else {
            panic!("skill install");
        };
        assert!(args.claude && !args.codex && args.force);
        assert_eq!(args.dir, Some(PathBuf::from("x")));
        assert!(parse(&["skill", "install"]).is_err());
        assert!(parse(&["skill", "install", "--force"]).is_err());
        assert!(parse(&["skill", "install", "--codex"]).is_ok());
    }

    #[test]
    fn login_takes_no_secret_argument() {
        assert!(parse(&["login", "--server", "https://m.example", "--key", "mzk_x"]).is_err());
    }
}
