/** The page in English. Its shape is the one every locale follows. */
import { docsUrl, releasesUrl, repoUrl } from '../links';

export const en = {
  meta: {
    title: 'Flottille: run a fleet of coding agents on your own machine',
    description:
      'Flottille runs the coding agents you already use on your Linux machine, from a ticket to its spec, then to the pull request: each in git worktrees prepared for it, with only the tools Flottille gives it, every call through one gate, and the agents it launches tied to it so none is ever lost.',
  },
  skip: 'Skip to content',
  nav: {
    main: 'Main',
    links: [
      { label: 'Window', href: '#demo' },
      { label: 'Specs', href: '#specs' },
      { label: 'The tree', href: '#tree' },
      { label: 'The gate', href: '#gate' },
      { label: 'Workspaces', href: '#workspaces' },
      { label: 'Install', href: '#install' },
    ],
    theme: 'Switch between light and dark',
    source: 'Source code on GitHub',
    cta: 'Install Flottille',
    menu: 'Open the menu',
    language: { label: 'Français', href: '/fr/', title: 'Lire en français' },
  },
  hero: {
    badge: 'Early work',
    badgeText: 'Flottille 0.2 · Linux x86_64',
    headline: 'Run a fleet of coding agents.',
    accent: 'Lose none of them.',
    lead: 'Flottille runs the coding agents you already use on your own machine, from a ticket to its spec, then to the pull request. Each works in git worktrees prepared for it, with only the tools Flottille gives it. When an agent launches others, they stay tied to it: the parent is told when a child reports, fails, gets stuck or needs it, and is woken when nothing happens.',
    install: 'Install Flottille',
    source: 'Source on GitHub',
    trust:
      'Linux · Rust daemon, CLI, MCP server and native window · AGPL-3.0 · no account, no login of its own',
  },
  demo: {
    label: 'The window',
    chapters: {
      session: {
        title: 'A session',
        caption:
          'A lead split the work between two workers. One reported, one is running, and the lead’s request waits for you in the rail.',
      },
      child: {
        title: 'A sub-agent',
        caption: 'Open any agent of the tree and read it. Only its parent writes to it.',
      },
      waiting: {
        title: 'Waiting for you',
        caption: 'The judge would not allow this call on its own. It says why; you deny or allow.',
      },
      project: {
        title: 'A project',
        caption:
          'Three repositories, two workspaces with a branch in each, a session in every place.',
      },
      run: {
        title: 'A run',
        caption: 'A task of the project, run from the window, its output kept with it.',
      },
    },
    note: 'Real screenshots of Flottille’s window. The projects, agents and conversations are invented, and the agent is a scripted stand-in.',
    previous: 'Previous screen',
    next: 'Next screen',
  },
  problem: {
    eyebrow: 'Why Flottille',
    title: 'A lead launches workers, then loses track of them.',
    lead: 'One worker ends its turn without a report. Another waits for an approval nobody sees. A third goes in circles. The work sits still for hours, because nobody knows what is happening.',
    before: {
      title: 'Agents in terminals',
      body: 'A worker that stopped looks exactly like one that finished. A built-in sub-agent lives inside its parent: nobody can open it or answer it. And an agent with a shell can do anything, so you end up watching it.',
    },
    after: {
      title: 'Agents in Flottille',
      body: 'Every agent is a real process Flottille owns, and every child a real session you can open. Flottille tells the parent what matters and wakes it, and every call an agent makes goes through one gate.',
    },
  },
  loop: {
    eyebrow: 'How it works',
    title: 'One piece of work, from your message to the report.',
    lead: 'You talk to the root agent. What happens below it is the agents’ business, and Flottille keeps every step of it in sight.',
    steps: [
      {
        step: 'Start',
        surface: 'a message or a ready spec',
        body: 'Write to an agent in a project, or launch the development of a spec: in the project’s folder, or in a workspace with a branch of its own in every repository.',
      },
      {
        step: 'Split',
        surface: 'agent_launch',
        body: 'The lead hands precise tasks to children, up to twelve at once per project, or starts a whole session for you in another workspace, which it pilots.',
      },
      {
        step: 'Act',
        surface: 'the gate',
        body: 'Every tool call is classed. Harmless ones pass; the rest go to a small judge model or to you, by the session’s mode.',
      },
      {
        step: 'Report',
        surface: 'deliveries',
        body: 'A child’s report, question, failure or silence reaches its parent, stored before it is sent. A led session that asks, reports or ends wakes its pilot.',
      },
      {
        step: 'Answer',
        surface: 'Waiting for you',
        body: 'What needs you is in one place. A led session asks its pilot first, which answers it or relays to you what only you can decide.',
      },
    ],
  },
  specs: {
    eyebrow: 'From ticket to spec',
    title: 'An agent writes the spec. You make the choices.',
    lead: 'Specs starts from a ticket, or from a sentence. An agent reads it and the code, asks you only what changes the result, and writes what a developer needs to build it without guessing. Specs is off until you turn it on in Settings.',
    steps: [
      {
        step: 'Ask',
        surface: 'Write the spec',
        body: 'From a ticket’s row, or New spec from an idea. The questions come in waves, each with two options at least and a recommended one, with why; you answer in one click.',
      },
      {
        step: 'Write',
        surface: 'C1, D1',
        body: 'The problem, the expected behaviour in sentences that can be checked (C1, C2…), each decision with the options set aside (D1, D2…), and what is out of scope.',
      },
      {
        step: 'Ready',
        surface: 'your gesture',
        body: 'Ready and Draft are yours alone, and Ready waits until no question is open. A ready spec is locked: no agent writes it any more.',
      },
      {
        step: 'Develop',
        surface: 'Launch development',
        body: 'A session in a new workspace linked to the tickets, its first message the spec. In progress, Review and Done follow that session and its pull request.',
      },
    ],
    points: [
      {
        label: 'Three modes',
        body: 'Alone, with no ticket. Internal: the ticket is read, never written. Or the ticket is the spec: its description is written at each Ready, and never over someone else’s change without asking you.',
      },
      {
        label: 'Amended as you decide',
        body: 'A choice you make during the development comes back to the spec as an amendment you accept or refuse, marked decided during development, its old text kept.',
      },
      {
        label: 'Reviewed with fresh eyes',
        body: '<code>/review</code>, or the pull request opening, starts a review: a pilot runs passes (the spec, bugs, the project’s standards), then a verifier, and delivers the confirmed findings to the session. They block nothing.',
      },
    ],
    footnote:
      'Off by default. Turned on once in Settings, Specs is on in every project but those where you turn it off; Review is switched on the same way.',
  },
  tree: {
    shotAlt:
      'The lead’s conversation: its two sub-agents, one in a turn, one ended with its report; the request it made; the report it received.',
    eyebrow: 'The tree',
    title: 'Sub-agents are real agents, tied to their parent for life.',
    lead: 'An agent’s children are not threads hidden inside it. Each is a session of its own, with its own context, that you can open and read. Flottille tells the parent everything that matters, and wakes it when something happens, or when nothing does.',
    points: [
      {
        label: 'The parent is told',
        body: 'A report, a question, a held call, a failure, or five minutes without a sign of activity: each reaches the parent at once. A child that is stuck is replaced once, and the parent hears of it.',
      },
      {
        label: 'Sessions it starts for you',
        body: 'The agent you talk to can start a whole session, in another workspace, that you see and talk to like your own. Led, it pilots it, woken when the session asks, reports or ends; handed, it lets it go.',
      },
      {
        label: 'One way to ask',
        body: '<code>ask</code>, and Flottille routes it: a child asks its parent, a led session its pilot, any other root asks you. You read every agent; only its parent writes to a child.',
      },
      {
        label: 'Quiet trees still get checked',
        body: 'A lead with children running and nothing delivered for twenty minutes, by default, gets one line per child: what it runs, for how long, what it waits for. The interval doubles while nothing changes.',
      },
      {
        label: 'Stopping a parent stops its tree',
        body: 'Deepest first, so no orphan keeps working in a worktree. A led session goes on when its pilot ends: it becomes yours.',
      },
    ],
    footnote:
      'A child launches no agent: only a root has the tool. A session an agent starts for you is a root, so it can launch children; a session it would start in turn comes to you.',
  },
  gate: {
    shotAlt:
      'The session’s rail: the tree of agents with their share of context, the workspace, and a request waiting for you, with the judge’s reason and the rules’ reason.',
    eyebrow: 'The gate',
    title: 'Every call an agent makes goes through one gate.',
    lead: 'The gate says what kind of call it is; the session’s mode says who answers it. No call waits for a human: the agent is answered at once, and the outcome reaches it later.',
    points: [
      {
        label: 'Harmless calls pass',
        body: 'Reading in the project, writing in a workspace, a command the rules know only reads, a task run in a workspace.',
      },
      {
        label: 'Ask, Auto or Full',
        body: 'In Ask, the rest is a card for you. In Auto, a small judge model on your own quota allows it or asks you: it cannot refuse. Full lets the rest through and records it, drawn in the alarm colour; a few calls come to you even there, such as ending another session or stopping a service.',
      },
      {
        label: 'Some calls always come to you',
        body: 'A forced push, rewriting history on a remote, a <code>.env</code> file, running as another user: a card with a strong warning, in Ask and Auto alike.',
      },
      {
        label: 'No shell, ever',
        body: 'Commands run without a shell: shell syntax is refused, never quoted around. Printing a login is refused in every mode.',
      },
    ],
    footnote:
      'Not a sandbox: a program an agent runs acts with your rights, and the gate does not see what that program touches.',
  },
  bare: {
    eyebrow: 'Bare mode',
    title: 'An agent has Flottille’s tools, and nothing else.',
    lead: 'Flottille runs the agent program you installed, with its own tools, settings, skills, plugins and MCP servers switched off. What it can do is this list: there is no other way to run a command or start an agent.',
    points: [
      {
        label: 'Forges and tickets through your own CLIs',
        body: 'Pull requests, checks and pipelines on GitHub and Bitbucket, issues on GitHub and Jira, through your <code>gh</code>, <code>bkt</code> and <code>acli</code>. Every write is a call to judge.',
      },
      {
        label: 'Your sign-in stays yours',
        body: 'Flottille has no login of its own and never reads an agent’s credentials. A secret you keep in its vault stays in your system’s keyring, and agents use it without ever seeing it. Secrets found in files or output are masked before they are stored or shown.',
      },
      {
        label: 'The web, read for it',
        body: '<code>web</code> reads a page or searches the web, never your machine nor a private network. A page it was shown passes; an address it built is judged, since it sends out what it holds.',
      },
      {
        label: 'Waking later, without polling',
        body: 'An agent subscribes to a pull request’s checks, review or approval, a pipeline it started or a ticket, or asks to be woken at a time, and ends its turn. The event wakes it.',
      },
    ],
    mock: {
      title: 'The tools of a lead',
      subtitle: 'bare mode',
      missing: 'What it does not have',
      missingItems: [
        'a shell',
        'its provider’s sub-agents',
        'your settings',
        'your skills and plugins',
        'your MCP servers',
      ],
      childNote:
        'agent_*, session_* and fs_* stand for their family; forge, tickets and vault come when the project has them. A child keeps files, runs and the web, then report and ask.',
    },
  },
  workspaces: {
    shotAlt:
      'A project page: three repositories, the main folder and two workspaces, each with its sessions and how far each repository is ahead.',
    eyebrow: 'Workspaces',
    title: 'One piece of work, one branch in every repository.',
    lead: 'A project is a folder: one repository, or several side by side. A workspace takes a git worktree of each, on one branch name, in one folder, and prepares it with the project’s own steps.',
    points: [
      {
        label: 'Made for several repositories',
        body: 'Each with its own base branch rule and remote. Steps can run once per repository, in dependency order.',
      },
      {
        label: 'Setup without shell hooks',
        body: 'Copy ignored files such as <code>.env</code>, link shared folders, run <code>npm install</code>; variables are injected into every command instead of a <code>.envrc</code>.',
      },
      {
        label: 'Your own git',
        body: 'Flottille runs your <code>git</code> binary, without a shell. The project’s settings stay in Flottille’s own folder: your repositories get only git’s worktrees and their branches.',
      },
      {
        label: 'Removal never loses work',
        body: 'A worktree with uncommitted files, or commits on no remote, is not removed: Flottille names them, and discards them only when your answer to its card says so.',
      },
    ],
  },
  window: {
    eyebrow: 'The window',
    title: 'A native window that stays quiet until something happens.',
    lead: 'Projects, their places and sessions on the left; the conversation in the middle; the agents, the workspace, the runs and what waits for you on the right. Written in Rust with GPUI: at rest it draws nothing.',
    points: [
      {
        label: 'One mark per session',
        body: 'Running, needs you, waiting on a timer or a pull request: said once, by shape as well as colour, and in words under the pointer.',
      },
      {
        label: 'Runs you do not forget',
        body: 'Every command an agent or you started, with its live output and a Stop. A project with a server running says so in the tree, and the services every project shares, started once, have a page of their own.',
      },
      {
        label: 'Everything that moves is animated',
        body: 'Short, ease-out and interruptible, with the desktop’s reduced motion honoured.',
      },
      {
        label: 'Its own colours, or your theme’s',
        body: 'Until you choose, your Omarchy theme’s colours, followed live, when one is found, and Flottille’s dark palette otherwise. A light palette is there too.',
      },
    ],
  },
  foundations: {
    eyebrow: 'Foundations',
    title: 'One daemon. Every client talks to it.',
    lead: 'A daemon owns the projects, the agents and their tree. The window is one client; the command line, a local MCP server and your own scripts are others.',
    items: [
      {
        title: 'A command line for everything',
        body: '<code>flottille</code>, or <code>flot</code>, drives all of it, with <code>--json</code> output and a <code>watch</code> stream of events, one JSON object per line.',
      },
      {
        title: 'A pilot door for outside agents',
        body: '<code>flottille mcp</code> lets a coding agent in your terminal start root agents, write to them, and read every agent’s state and conversation.',
      },
      {
        title: 'Events you can resume',
        body: 'Every change is a numbered event, stored. A client that drops its connection resumes from the last one it saw.',
      },
      {
        title: 'One local store',
        body: 'Conversations, tool calls, approvals and deliveries in one SQLite file, in your XDG folders.',
      },
      {
        title: 'Generic by rule',
        body: 'Nothing tied to one machine, desktop, forge or agent: paths from XDG, links opened by your system.',
      },
      {
        title: 'Compaction you choose',
        body: 'Past a threshold, at the end of a turn, a model you pick summarizes the conversation, and the agent goes on in a new session with it and its latest messages word for word. Or the agent writes its own handoff.',
      },
    ],
  },
  next: {
    eyebrow: 'Next',
    title: 'After 0.2.',
    lead: 'What Flottille’s milestones plan next, in this order, without dates.',
    items: [
      {
        label: '0.3',
        title: 'External MCP servers, behind the gate',
        body: 'An MCP server you declare once becomes one tool for every agent, its version pinned and each call through the gate. agent-browser and agent-desktop first.',
      },
      {
        label: 'Then',
        title: 'Beyond this machine',
        body: 'A network transport, a client on your phone, and other machines.',
      },
    ],
  },
  strip: {
    before: 'Bring the agents you already installed and signed in to. Flottille drives them over',
    emphasis: 'ACP',
    after: 'and gives them its tools over MCP.',
    forgesLabel: 'Forges and trackers',
    forgesNote: 'through your own gh, bkt and acli',
  },
  install: {
    eyebrow: 'Install',
    title: 'Install Flottille.',
    lead: 'A stable release is out for Linux x86_64. A beta, ahead of it, is released at every merge. Both install into ~/.local/bin, without root.',
    stable: 'stable',
    beta: 'beta',
    stableTab: 'Stable',
    betaTab: 'Beta',
    program: {
      label: 'Install',
      title: 'The program',
      body: 'The daemon, the command line, the MCP server and the window, in one package for Linux x86_64. This command runs Flottille’s installer, which checks the package’s SHA-256 sum before installing.',
      script: 'View the script',
      releases: 'All releases',
    },
    cards: [
      {
        label: 'First steps',
        title: 'Your agents, your project',
        body: 'Check which agent programs are installed and signed in, register a project folder, open the window.',
        command: 'flottille doctor\nflottille project add ~/app\nflottille window',
        cta: 'The command line',
        href: `${docsUrl}/cli.md`,
      },
      {
        label: 'Advanced',
        title: 'The pilot door',
        body: 'Let a coding agent running in your terminal drive Flottille: its MCP client runs flottille mcp. For Claude Code, once:',
        command: 'claude mcp add --scope user flottille -- flottille mcp',
        cta: 'The pilot door',
        href: `${docsUrl}/cli.md#flottille-mcp`,
      },
    ],
    copy: 'Copy the command',
    footnote:
      'Early work. Needs the agent programs you use, installed and signed in, and the libraries the window draws with: fontconfig, freetype, xkbcommon, wayland-client or libxcb, a Vulkan loader and driver. AGPL-3.0-only.',
  },
  notFound: {
    meta: 'Page not found · Flottille',
    eyebrow: '404',
    title: 'There is no page at this address.',
    lead: 'It may be mistyped, or the page has moved. Everything about Flottille is on its home page.',
    home: 'Back to the home page',
    install: 'Install Flottille',
  },
  footer: {
    tagline:
      'Flottille runs coding agents on your own machine, and keeps every one of them in sight.',
    theme: 'Switch between light and dark',
    columns: [
      {
        title: 'Product',
        links: [
          { label: 'The window', href: '#demo' },
          { label: 'How it works', href: '#loop' },
          { label: 'From ticket to spec', href: '#specs' },
          { label: 'Next', href: '#next' },
          { label: 'Install', href: '#install' },
        ],
      },
      {
        title: 'Ideas',
        links: [
          { label: 'The tree', href: '#tree' },
          { label: 'The gate', href: '#gate' },
          { label: 'Bare mode', href: '#bare' },
          { label: 'Workspaces', href: '#workspaces' },
        ],
      },
      {
        title: 'Resources',
        links: [
          { label: 'Source code', href: repoUrl },
          { label: 'Design', href: `${docsUrl}/design.md` },
          { label: 'Command line', href: `${docsUrl}/cli.md` },
          { label: 'Releases', href: releasesUrl },
        ],
      },
    ],
    license: 'AGPL-3.0-only',
    status: 'Rust · ACP · MCP · GPUI. Linux first. Early work.',
  },
};

export type Copy = typeof en;
