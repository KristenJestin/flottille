# Tickets

The ticket a workspace is about: its title, state, description and comments, read on the tracker
and shown beside the workspace. The second step of the milestone "Forges and tickets"
(`docs/design.md` §13), after [`forges.md`](forges.md). What a workspace shows is read only. The
agents' `tickets` (below) lists, searches, reads and writes the tracker's tickets, the writes
under the gate, on GitHub as on Jira. Locks (a project or a tracker kept read only) are planned,
as their own feature.

Two trackers are read: the issues of GitHub, through the user's own `gh`, and Jira (Cloud),
through Atlassian's own command line, `acli`.

## Linking a workspace to a ticket

A workspace has at most one ticket, kept with it in the store. **The project's tracker says which
tickets it takes**, and nothing is guessed: `[tracker]` in the project's file, set in the project's
Settings in the window (`docs/projects.md`):

| Tracker | Written | Reads |
|---|---|---|
| `kind = "github"`, `repository = "api"` | `#123` (or `123`) | issue 123 of that repository, on its declared GitHub forge |
| `kind = "jira"`, `site`, `projects = ["ABC"]` | `ABC-123` (any case, kept in upper case), its project one of `projects` | the work item `ABC-123` on that site |

`123` is accepted because a shell takes a word starting with `#` for a comment. A ticket is
accepted only in its tracker's form: `ABC-1 is a Jira key, and this project's tracker is GitHub
issues of api: write an issue number, #123`, `#4 is a GitHub issue, and this project's tracker is
Jira on acme.atlassian.net (ABC)`, `XYZ-1 is not in a Jira project of this project's tracker …`.
A project with no tracker takes no ticket: `no tracker set for this project: choose it in the
project's Settings (the window), or write its [tracker] in the project's file; Flottille never
guesses it`. Anything that is neither form is refused when it is typed (`refused: x is not a
ticket …`), so that what reaches a command line is always a number or a key and never an option.
Linking checks the writing of the reference and its tracker, not that the ticket exists: reading
says that.

A GitHub tracker's repository must be one of the project's whose forge is declared on GitHub
(`forges.md`, "The forge of a repository"); its issues are read with `-R` its declared
`owner/name`, once the forge agrees with the repository's remote.

It is linked:

- **at its creation**: `flottille workspace create <project> <name> --ticket ABC-123`
  (`workspace.create {ticket}`), or the optional ticket field of the window's new-workspace
  form;
- **later**: `flottille workspace ticket <project> <name> <ticket>` (`workspace.link_ticket`),
  or the ticket row of the session page's `WORKSPACE` section;
- and **unlinked** with `flottille workspace ticket <project> <name> --clear`, or the row's
  unlink button.

Each change is an event, `workspace.ticket {project, workspace, ticket}` (`docs/events.md`), the
ticket being none when unlinked.

## The user's own command lines

Both are spawned without a shell, as `git` and `gh` are, with the daemon's environment (the
user's), so that the user's own sign-in works; a call is cut after 30 s.

- **Flottille never reads, keeps nor prints a token.** It never runs `gh auth token` nor
  `--show-token`, never reads `gh`'s or `acli`'s configuration folder. Of `gh auth status --hostname
  github.com` it reads the exit code alone: 0 is signed in. Of `acli jira auth status` it reads
  the exit code and the `Site:` line, nothing else (an e-mail there is never kept).
- **What a tracker says is masked** before it is shown or stored (titles, descriptions, comments,
  errors), as every output is (`flottille_core::secrets`).
- **The reads and the writes Flottille runs are known.** Of `acli`, the reads are `acli jira auth
  status`, `acli jira workitem view <KEY> --json --fields summary,status,description,comment,issuelinks,attachment,assignee,parent,*navigable`
  (`--fields status` or `--fields comment,attachment` alone for the status of a write and the rounds'
  comments), and `acli jira workitem search --jql <JQL> --fields key,summary,status,assignee,labels --json
  --limit 200`, `workitem link type --json`, `project view --key <P> --json` (a project's work item types and versions) and `workitem view <KEY> --json --fields issuelinks` (the link types and an item's links; the JQL of a `list` or a `search` is in `docs/tools.md`); its writes (`workitem create`, `comment create`, `comment update`, `comment delete`, `edit`, `transition`, `link create`, `link delete`, below) run
  only for a `tickets` call the gate let through, and the tests look at every call the fake
  received. Of `gh`, the reads are `gh issue view <n> -R github.com/owner/name --json
  number,title,state,body,comments,url,milestone` and `gh issue list` (`docs/tools.md`, "The tickets");
  `gh api repos/<owner>/<name>/milestones` lists a repository's milestones ("Milestones" below); its
  writes (`issue create`, `comment`, `edit`, `close`, `reopen`, for milestones `gh api` with `--method POST` and `PATCH`, for a status `project list`,
  `field-list` and `item-edit`, and for links and comments `gh api` on the issue's `sub_issues`,
  `dependencies/blocked_by` and `issues/comments/<id>`, read first with `gh api` on the issue for its id) run only for a `tickets` call the gate let through. A key is parsed first, so it is a number or `ABC-123`, and a JQL filter is
  quoted, never spliced. A text written is passed as one argument, never through a shell.
- **Agents never get that sign-in.** An agent's own command runs have the forge tokens emptied and
  `GH_CONFIG_DIR` pointed at an empty folder (`docs/tools.md`), so `gh` has no login there.
  `acli`'s sign-in lives in the user's home, which no variable of ours moves, so **an `acli` line an
  agent runs is the gate's**: what only shows or lists passes as a read, as `gh`'s reads do, what
  writes is judged (the card says it writes to the tracker signed in as the user), and what
  touches the sign-in is base (`docs/tools.md`, "`acli` in a run"); an agent still reads and
  writes the tickets with `tickets`.

## The Jira site

**A Jira read is refused when `acli`'s active sign-in is not on the tracker's site**, since `acli`
reads from the site it is signed in to and a key such as `ABC-1` may exist on several: `acli is
signed in to other.atlassian.net, and this project's tracker is Jira on acme.atlassian.net:
nothing was read; switch acli to it (`acli jira auth switch --site acme.atlassian.net`) or correct
the project's tracker`. A status with no `Site:` line is refused the same way. Nothing is asked of
Jira then.

**That check is the guarantee**, and every read and every write goes through it first:
`workspace.ticket`, `project.ticket`, and the agents' `tickets` `show`, `list`, `search` and each
write, which then says `nothing was written`. The work item itself
cannot give it: its `self` link is on the site's own host when `acli` is signed in with an API
token, but on an Atlassian host that names no site when it is signed in with OAuth
(`https://<…>.prod.atl-paas.net/rest/api/3/issue/…`, or
`https://api.atlassian.com/ex/jira/<cloud id>/…`). So a `self` on the tracker's site or on such a
host is taken, and **only a `self` that names another site is refused**, in case the sign-in
changed between the check and the read: `acli answered ABC-123 from other.atlassian.net, and
this project's tracker is Jira on acme.atlassian.net: nothing of it is shown; check the site acli
is signed in to (`acli jira auth status`)`. A work item with no `self` is not shown either.

## What is read

| | GitHub issue | Jira work item |
|---|---|---|
| title | `title` | `fields.summary` |
| state | `open` or `closed` | the status's name (`In Progress`), and its category (`statusCategory.key`) |
| link | `url` | `https://<site>/browse/<KEY>`, the tracker's configured site |
| description | `body` | `fields.description` |
| comments | `comments[]`: `author.login`, `createdAt`, `body` | `fields.comment.comments[]`: `author.displayName`, `created`, `body` |

A description or a comment longer than 20,000 and 4,000 characters is cut, saying so; only the
newest 30 comments are kept, the number of older ones is said.

What an agent writes carries nothing of Flottille, and is known by Flottille's record of it
([`forges.md`](forges.md), "What Flottille posts is recorded"): a comment it posted is shown as
`<author> (posted by an agent)`, by the id GitHub gave it or, where the tracker gave none (Jira),
by a hash of its text, one comment for one post. A description is the agent's while it still reads
as the agent left it. A comment or a description that still ends with the old marker (GitHub) or
footer (Jira) is shown the same way, without it.

### Jira's text

Jira Cloud's descriptions and comments are Atlassian Document Format (ADF), a JSON tree. **An
agent writes Markdown, as on every forge**, and Flottille converts it on each Jira write (below);
the tree it reads is turned back into the Markdown it came from (`crates/flottille/src/adf.rs`), so
what an agent reads is what it wrote, and an edit keeps the formatting it did not touch. A
description that is already a string is taken as it is. **Nothing is ever rendered as HTML.**

| Markdown | ADF |
|---|---|
| `#` to `######` | `heading` (level 1 to 6) |
| paragraphs; a line break inside one | `paragraph`; `hardBreak` |
| `**bold**`, `*italic*`, `~~strike~~`, `` `code` `` | the marks `strong`, `em`, `strike`, `code` |
| a fenced block, with its language | `codeBlock` (`attrs.language`) |
| `-` and `1.` lists, nested | `bulletList`, `orderedList` with `listItem` |
| `[text](url)`, a bare address | the `link` mark |
| `> quote`, `---` | `blockquote`, `rule` |
| a table, as wide in every row as its header | `table` with `tableHeader` and `tableCell` |

**Nothing is dropped.** Raw HTML, an image (`![alt](url)`), and a table Jira would not take stay in
the document as the text they were written as. Inside a quote or a list item, where ADF takes only
paragraphs, lists and code blocks, a heading becomes a bold paragraph and a table or a rule stays
text. A code mark goes beside a link and no other mark, as Jira holds it. A text with no Markdown
in it is paragraphs, a line break staying a line break.

**Reading** gives, for the same nodes, the Markdown above (a table is `| a | b |` rows under a
`| --- |` line), a mention as its name (`@Ada Lovelace`, see "A review reads Jira" below), a link card as its address, a hard break as a line break.
An image or a file (`mediaSingle`, `mediaGroup`, `media`, `mediaInline`) is a line where it stands:
`[image: <name>, not shown: ask the user to paste it if it matters]`, or `[file: <name>, not
shown]`; an external image (`type: "external"`) gives its address as its name. The name is the
media's `alt`, which is the attachment's file name (the media's `id` is not the attachment's), and
the type is the attachment's `mimeType` when one has that name, else the name's extension. Flottille
cannot show it: `acli` has no command that downloads an attachment, and its address needs the
user's credentials, which Flottille never reads, so that address is never fetched nor shown. The
same text is what a subscription delivers of a new comment. Anything else (status lozenges) is
left out. A character that Markdown would
take for markup (`*`, `` ` ``, `[`, `<`, `~`, `_` at a word's edge, a line starting with `#`, `>`,
`-` or `1.`) is written with a backslash, so that it comes back as the text it was.

**What an agent posts is found again by its words.** The record of a Jira comment is a hash of its
text (`forges.md`, "What Flottille posts is recorded"). What is recorded is the text after the
round trip (Markdown, ADF, Markdown), the text a read gives, so the match does not rely on Jira
keeping anything but the tree. What Jira rewrites on its own (a smart link) still breaks the match:
that comment is then shown as a person's and `from: people` delivers it. A comment posted through
the REST API (a mention, a reply) and an edited one are recorded by the id Jira answers, so they
do not depend on the words. The
maintainer checks one real Jira comment, as for the shapes below.

### What `acli` prints is assumed, and the maintainer checks it

No real `acli` is installed where this was written, none may be run there, and Atlassian's
documentation of `acli jira workitem view`
(<https://developer.atlassian.com/cloud/acli/reference/commands/jira-workitem-view/>) gives its
flags (`--json`, `--fields`, default fields `key,issuetype,summary,status,assignee,description`)
and **no example of its output**. The shape read here is therefore an assumption: Jira's REST work
item as `acli … --json` is expected to print it,

```json
{"key": "ABC-123", "self": "https://acme.atlassian.net/rest/api/3/issue/10001",
 "fields": {"summary": "…", "status": {"name": "In Progress"},
            "description": {"type": "doc", "version": 1, "content": ["…"]},
            "comment": {"comments": [{"author": {"displayName": "…"}, "created": "…", "body": {"type": "doc", "…": "…"}}]}}}
```

Also assumed: `acli jira auth status` prints the active site on a line `Site: <host>` (the
site check above reads it, and refuses when it is missing), `--fields summary,status,description,comment,issuelinks,attachment,assignee,parent,*navigable` returns the comments and the attachments (the
documentation's own example is `--fields summary,comment`), and `acli jira auth status` ends with 0
when signed in and non-zero when not (its page does not document its exit codes). The reading
tolerates a description that is a string and `fields.comment` being the array itself. **The
maintainer checks Jira on their work machine** (`flottille workspace ticket <project> <name>
ABC-123`, then `workspace show`); a different shape shows as an empty title or description, and
the fix is in `crates/flottille/src/tickets.rs` (`work_item`).

## What a failure says

**`gh` or `acli` missing, or not signed in**, is said in the ticket's `problem`, with what to do
(`gh auth login`; `acli jira auth login`), and `workspace show` prints it under the ticket's
reference. A ticket the tracker does not know, a call that fails or is cut, an answer that is not
JSON: the same, with the tracker's own first line, masked. The rest of Flottille works as before.

**A write that is cut is not a failure**: it is read back, and said done or not known
([`forges.md`](forges.md), "A write cut off"). A creation is found by its title among those the
signed-in user made since the call began. **Assumed**, as the other shapes of this page: that
`acli`'s search takes `creator` and `created` in its JQL, and that a view with `*navigable` gives the
work item's `created`; without it, the search's own window is what bounds it.

## When it is read

**On demand**: `workspace.ticket {project, name}` (and so `flottille workspace show` and the
window's `WORKSPACE` section, when a page opens or the ticket is linked or unlinked) and
`tickets` `show` read it now, or give the read of the last 30 s ("How fast it is read" below); a
workspace keeps only the reference, and what it shows is as fresh as that read.

**And continuously**: every ticket of a declared tracker is read by the daemon on its own,
incrementally, its title, state, assignee, labels and status kept in the store and its changes
said as `item.*` events ([`items.md`](items.md)); its description is not kept, nor its comments,
except those of a Jira work item a subscription follows (below).
`tickets` `list` answers from that store once a round of the tracker worked, saying its age;
`search`, and a `list` with `updated_within`, ask the tracker; `show` reads live and stores what it read; a subscription to a ticket hears those
events.

### Attachments

A work item's attachments (`fields.attachment`, read with the item, so cached with it) are listed
at the end of `tickets show`, one line each: file name, type, size, who added it and when, the first
30 and then `… and N more`. They are named, never shown (the same words as an image in a text): the user can paste one into the
conversation. `workspace.ticket` gives them all as `attachments: [{name, type, bytes, author, at}]`.
Their `content` address is never kept.

## How fast it is read

- **Together.** The check that the program is signed in (to the right site, for Jira) and the read
  of the ticket itself are asked at the same time, not one after the other. When the check says
  no, its problem is the one said and nothing of what the tracker answered is shown, as before;
  the ticket was asked of the tracker meanwhile, which used to be avoided and is not now (a
  Jira work item is still checked to come from the declared site).
- **Given again for 30 s.** The daemon keeps the last read of each ticket, by project and key,
  and gives it to the next `tickets` `show` of it and to `workspace.ticket` (so to the window's
  session link, and to linking a ticket then opening its page), saying how old it is on `show`
  (`(as read 12 s ago; "fresh": true reads it again)`) and by `read_at` in `workspace.ticket`.
  `fresh: true` and `detail: full` read it again at once, and keep what they read. Asked again
  while it is being read (the window asks from several places at once), the ticket is not asked
  of the tracker a second time: the later call waits for the read and is given what it gives,
  its failure included. A read that fails is never kept: the next call asks again. A write through Flottille (`tickets` `create`, `comment`, `edit`, `close`, `reopen`,
  `status`) drops everything kept. A subscription's own reads never use it.

[`forges.md`](forges.md), "How fast `forge show` is read", has the same for pull requests and the
developer log's `reads`.

## The protocol and the command line

- `workspace.ticket {project, name}` answers `{project, workspace, ticket, tracker, repository,
  title, state, url, description, comments: [{author, at, body}], older_comments, attachments,
  read_at,
  problem}`; with no ticket linked, `ticket` is null and the rest is absent; when it cannot be
  read, `problem` says why (`docs/protocol.md`).
- `workspace.link_ticket {project, name, ticket}` links, or unlinks when `ticket` is null, and
  answers as `workspace.ticket` does.
- `workspace.create {…, ticket?}` links at creation.
- `project.ticket {project, ticket}` reads a ticket before any workspace has it, for the
  new-workspace form's preview: `{project, ticket, tracker, tracker_said, problem, …}` with the
  fields of `workspace.ticket`; `problem` says why it cannot be taken or read (no tracker, another
  tracker's form, another Jira site, a read that fails).
- `flottille workspace show <project> <name>` prints the ticket after the steps, and `--json`
  holds what `workspace.ticket` answered under `ticket_read` (the reference itself is
  `ticket`, in `workspace list` too) (`docs/cli.md`).

## The program it needs

Choosing Jira says whether `acli` is found, its version and whether it is signed in (`acli jira
auth status`'s exit code), and GitHub issues the same for `gh`, in the project's Settings and in
`flottille doctor`; a missing `acli` shows its installation page
(<https://developer.atlassian.com/cloud/acli/guides/install-acli/>), a signed-out one `acli jira
auth login` with a button that copies it. See [`forges.md`](forges.md), "The programs it needs".

## The window

The session page's `WORKSPACE` section shows the ticket under the repositories: its reference,
its state and its title, which open the ticket on its tracker with the system's default handler
on a click, or what stops it from being read. Beside it, a field links another ticket (Enter),
and a button unlinks it. The form that makes a workspace has an optional ticket field, and **previews the ticket as it is
typed**: once typing rests (300 ms) it asks `project.ticket` and shows the tracker and the title,
or why the ticket is not taken, before anything is created.

## What a spec writes

With Specs on (`docs/extensions.md`, "Specs"), the user's gestures on a spec write to the tracker,
through the same writes as the agents' `tickets` (below: `gh issue edit`, `create`, `comment`;
`acli jira workitem edit`, `create`, `comment create`), recorded the same way, and nothing of
Flottille in them: no marker, no footer, no "by an agent". They are the user's gestures, so the
gate is not asked; nothing else writes a ticket for a spec.

- **The ticket is the spec.** At each Ready the spec's tickets are read again (`gh issue view`,
  `acli jira workitem view`). Each one whose description is as Flottille last read or wrote it (a
  hash of its whole text, masked, whitespace and the markup a tracker rewrites left out, as for
  the record of a post) gets the spec as its description, in Markdown: its sections in their
  order, `C` and `D` numbered. The ticket is read again after the write, and what the tracker holds
  then becomes the last read (what was sent, when that read fails: a tracker rewrites markup, a
  link kept as its text), and the description is
  recorded as Flottille's by the ticket's key ([`forges.md`](forges.md), "What Flottille posts is
  recorded"). A ticket Flottille never read (a spec made with `spec new --ticket`) is not known to
  be as it last read it (it says "Flottille has not read ABC-8 yet"): the user chooses, as when it
  changed. A spec with no ticket creates one with its title, in the tracker's only Jira project
  (with several, the creation fails and says so); when the ticket is opened and its key cannot be
  read, the spec says to link it with `spec link`. A creation that is cut is found by its title and
  linked; not found, the spec says that it is not known whether the ticket was created, never that
  none was. Any failure says why on the spec, which stays Ready.
- **Internal.** The ticket is read, never written. The comment of where the spec departs from it
  is posted at Done only by the user (`spec.departures {post}`), on each ticket, and recorded by
  the id of the comment, as an agent's comment is: GitHub gives it, and on Jira it is bound by the
  read of the work item right after the post. A comment whose id is not found is recorded by
  nothing, never by its words: it is not marked as Flottille's, and a person's comment with the
  same words never is. The post is kept per ticket: one that failed on a ticket is made again only on those it did not reach.

The rounds keep no description, so a description a spec wrote emits no event. A comment the user
posts for a spec is recorded as an agent's is: it shows `posted by an agent`, and `from: people`
leaves it out.

## The agent's tool `tickets`

`tickets {action, …}` (`docs/tools.md`, "The tickets"): `list` every ticket of a state in one call
(by label, assignee and `updated_within`), `search` with words, `in_comments` or `jql`, `show` the workspace's ticket or another of the
project's tracker by its key, `types` the work item types of a Jira project, `fields` the fields of one ("Fields of a type" below), `sprints` the open sprints of its boards, `milestones` the milestones of a GitHub repository or the versions of Jira's projects, `progress` their tickets grouped with the work on each ("Progress" below); `create` (on Jira also under a parent, in a sprint and in a version; on GitHub in a milestone), `milestone_create` and `milestone_edit` (GitHub, "Milestones" below; refused on Jira, "Versions"), `comment`, `log_time` (Jira, "Logging time" below), `time_spent` and `worklogs` (Jira, "Reading worklogs" below), `edit` (labels on both; on GitHub assignees, on Jira the assignee), `close` (on
GitHub, completed or not planned), `reopen` and `status` (on GitHub, the Status of the issue on its
Projects board, `docs/tools.md`), each to judge, held in Ask and allowed in Full as the other writes are. A key the
tracker does not take, or a creation in a Jira project that is not one of the tracker's, is
refused, and nothing is asked of any tracker. A GitHub search stays in the tracker's repository:
a query holding `repo:`, `org:`, `user:`, `is:pr` or `type:pr` is refused, and only the issues
whose link is the tracker repository's are kept, the others counted. Every agent of a project that declares a tracker has
the tool, in `main` as in a workspace, whether a ticket is linked or not (a session running
when the tracker is declared is told, `docs/tools.md`, "When the tools change"). Until #141 `show` was `ticket_read`.

`list` answers from what the daemon's rounds keep ([`items.md`](items.md), "What reads this
stream"), with its age (`… : 2 (as of 3 min ago)`); before the first round of the tracker worked,
it asks the tracker. A `search` always asks the tracker, since the rounds keep no description nor
comment: Jira's `text ~` (`comment ~` for `in_comments`), GitHub's `in:title,body,comments`, its
answer saying where it looked; the same search within 30 s is given again. `updated_within` is a
date the rounds do not keep of a Jira work item (`acli` refuses `updated`): a list with it asks
the tracker too. An agent's `jql` is put in parentheses after the tracker's projects, and refused
when it could leave them (`docs/tools.md`, "The tickets").

### A long description

A description of thousands of characters (Jira's often are) is read and changed a part at a time
(#1836), so that an agent neither pages through it to find one paragraph nor sends it all back to
change one.

- **Reading.** `show` gives the description as before when it fits in one answer. One longer than
  the room an answer has (the user's limit of a tool result, `docs/tools.md`, "Long results"), or
  cut at 20,000 characters, comes with its **outline** first: its headings, each with the size of
  its section (`- Setup (240 characters)`, a sub-heading indented), and how to read a part.
  **`section`** (a heading's text, whatever its case, with or without its `#`) gives that section
  alone, its heading first and its sub-sections with it, whole: it is not cut at 20,000. A name no
  heading has is refused, naming the headings; one two headings have is refused too.
  **`find`** (some words, whatever their case) gives each passage that holds them with about 200
  characters around it, the passages that meet joined, each under the heading it is in
  (`["TOKEN rotates" is found 1 time in the description: … [in "Notes"] …]`), the first 20 and the
  number of the others. The headings are the description's own, at its top level (not in a list,
  a quote or a code block): Markdown's on GitHub, Jira's `heading` nodes as a read gives them.
- **Editing.** `edit` takes, instead of the whole `body`, one of: **`append`** (Markdown added at
  the end), **`replace`** and **`with`** (one passage, quoted exactly as `show` gives it, and its
  new words, empty to take it out) or **`section`** and **`body`** (what is under that heading
  replaced, the heading kept). Two of them at once, `replace` without `with`, `with` without
  `replace` or `section` without `body` are refused before anything is asked; so is a passage
  found more than once or not at all (`refused: the passage is found 2 times in the description:
  quote more of it, …`), and a section no heading names.
- **On the tracker's own document.** The description is read as the tracker holds it (GitHub's
  body with `gh issue view --json body`; Jira's ADF with `acli jira workitem view <KEY> --json
  --fields description`), never masked nor cut, and only the part changes: on GitHub, the text of
  the body; on Jira, the blocks of the document. `append` adds the blocks of its Markdown at the
  end. `section` replaces the blocks between its heading and the next heading of its level or
  above; it is refused when the section does not end there as it reads (a heading inside a panel
  ends it in a read), or when it holds what a read does not show as it is (a media, a panel, an
  expand, an extension, an emoji, a status, an underline), which it would delete unseen.
  `replace` changes the one text node that holds the passage, within the block the passage was
  found in, when the passage has no character a read escapes or puts on a line of its own and its
  new words are plain (its marks, the nodes beside it, a mention, an emoji, a card, the attributes
  of its paragraph all kept); otherwise it writes again from their Markdown only the blocks the
  passage runs across, refused when one of them holds what its Markdown does not give back: a kind
  a read does not show, an attribute it does not write (any `localId`, a merged cell's `colspan`
  or `rowspan`, a cell's `colwidth` or `background`, a table's layout, a link's attributes but its
  address and title), a table whose first row is not its header alone, or a cell holding more than
  one paragraph, a list or a line break. Nothing is lost unseen. Every other block is sent as Jira
  gave it, node for node. A description Jira holds as plain text, not as its document, is refused
  a part at a time (writing it back would rewrite it whole): it is edited whole, with `body`.
  The document goes as a whole description does ("Jira's writes": `--description-file`, or Jira's
  REST API when it holds a mention).
- **Held as a whole edit is, its card showing the part alone**: `It changes only the section
  "Setup" of the description of ABC-1, the rest kept as the tracker holds it`, then `Before:` and
  `After:` (an `append`'s before is nothing), masked, in place of `Its body`. The part is read
  again when the user allows it: a description changed meanwhile so that the part reads otherwise
  is not written, the request waiting for the user again as it is now, and the edit is made on the
  description as it is then. A part an agent changed does not make the description the agent's
  (`What is read`): the rest is still the people's.

### A field given empty

**No edit drops a field it was given** (`edit`, `comment_edit`, `milestone_edit`, `worklog_edit`;
#2356, `crates/flottille/src/given.rs`). A field left out, or `null`, stays as it is (a `null`
`assignee` on Jira takes the assignee away). An empty `body` of an `edit` empties the description:
`gh issue edit --body ""` on GitHub, and on Jira the document of one paragraph with no words, given
to `acli` as any description is. An empty `description` of a `milestone_edit` empties the
milestone's. The answer ends with `Its description is empty now.` Any other field given empty (`title`, `labels`, `milestone`, a worklog's `comment`…) is
refused by its name before the user is asked (`refused: tickets edit: title is given empty: leave
it out to keep it as it is, or say what it becomes; nothing was written`; a list of blank names is an
empty one), and so is a field of
another action (`refused: tickets edit takes no status`). **Assumed, and the maintainer checks it**:
that `acli` replaces a description by that empty document.

### Subscribing to a ticket

A session may be subscribed to its workspace's ticket without asking, when the user set its events
(`docs/extensions.md`, "Automatic subscriptions"; none by default).

**`subscribe {ticket?, workspace?, events, from?, minutes?}`**: each of `events` of the ticket
(the one named, or the workspace's) wakes the agent, as a `subscription` delivery
(`docs/design.md` §5.6), until the ticket is closed, with the same shape as `forge` `subscribe`:
the agent subscribes once (`it wakes you at each of these events until the ticket is closed; no
need to subscribe again`). The events are `commented` (a new comment, its author and an excerpt),
`status` (Jira's status moved, or the ticket was reopened), `assigned` (its assignees changed) and
`closed`, which ends any subscription to it, said: a GitHub issue closed, or a Jira work item moved
to a status of the category `done`, whatever the status is called (its item's state is `closed`
then, "What is read"). `from: people` leaves out a bot (a GitHub login `app/<name>` or
`<name>[bot]`, as for a pull request) and a comment known as posted by an agent; `minutes`,
optional and with no cap, is a deadline: past it the agent is woken once and the subscription
ends; without it there is none. A ticket already closed (or a Jira work item already in a `done`
status) is refused, `the ticket ABC-1 is already closed (it is in Done)`: nothing would end the
subscription. `show` ends with the agent's subscriptions to tickets (`Your
subscriptions:` then `- ticket #5 of api: commented, until the ticket is closed`, or `for 52 min
more` with a deadline). The
ticket is read once and stored first: what is so now is no event. The answer says when the rounds
do not see it yet, and so miss what happens before their next one: the tracker had no complete
round (it never worked), or the item is not stored (a Jira work item whose status Jira gives no
category for). **A Jira work item's comments are read by the rounds only while a subscription
to its `commented` follows it** (`acli jira workitem view <KEY> --json --fields comment`, one
call per followed work item that changed: the one the round's search lists in its window, since a
search never prints `updated`, below), since a tracker's every work item would cost one call each;
a comment is then an `item.commented` as on GitHub, and an agent's own, known by its record,
is said `posted by an agent` and left out of `from: people`. Subscribing again to the same
ticket replaces the agent's subscription (its events, `from` and deadline); **`unsubscribe {ticket?}`** cancels those to the ticket
named, every one when it names none. The events are the rounds' (`item.commented`,
`item.changed`, `item.closed`): a subscription hears as often as the rounds come. A status,
assignment or closing says who made it when the tracker's history gives it (`docs/items.md`, "Who
did it": GitHub's issue events; none through `acli`, so a Jira change says `by someone the tracker
does not name`). It is listed,
cancelled and ends as a pull request's (`docs/protocol.md`, "The subscription methods"); the
window's rail names it `Ticket #5 of api` or `Ticket ABC-1`.

### Jira's writes

Through the user's own `acli`, each once the site is checked (above), the texts passed as they
are written (a text holding what looks like a secret is base for the gate, as on GitHub):

| Write | `acli` |
|---|---|
| `create` | `jira workitem create --project <P> --summary <title> [--description-file <file>] [--assignee <who>] [--type <type>] [--label a,b] [--parent <key>] --json`, `P` one of the tracker's projects (the only one when it has one); with no type, the project's default |
| `create` in a sprint | `jira workitem create --from-json <file> --json`, then `jira workitem edit --key <K> --assignee <who> --yes` when it has an assignee ("Parents and sprints", below) |
| `comment` | `jira workitem comment create --key <K> --body-file <file>` |
| `edit` | `jira workitem edit --key <K> [--summary <title>] [--description-file <file>] [--assignee <who> \| --remove-assignee] [--labels a,b] [--remove-labels c] --yes` |
| `close`, `reopen`, `status` | `jira workitem transition --key <K> --status <name> --yes` |

**The text of a description and of a comment is Markdown converted to ADF** (above), and passed
to `acli` through a file (`--description-file`, `--body-file`; `acli` takes "plain text or Atlassian
Document Format" in both), never on the command line: the file is in a folder of the daemon's
runtime folder that only the user can open (`0700`, the file `0600`), and both are removed once
`acli` has answered. The conversion is of the text the gate judged, as it was shown (one that looks like a secret is
base for the gate, and nothing is masked in what is sent); the Markdown parser is the `markdown` crate,
already in the tree for the window. **The summary, the description and the assignee of `create`
and `edit` are built in one place** (`work_item_fields`).

### Links and comments

The family of what ties tickets together, and of an agent's own comments (#365). Every write of it
goes through the gate like the others; `link_types` and what `show` adds are reads.

**A link reads `ticket kind other`**: `{"action": "link", "ticket": "ABC-2", "kind": "blocks",
"other": "ABC-1"}` is `ABC-2 blocks ABC-1`, and `kind: "is blocked by"` with the two swapped is the
same link. The gate's card says it in those words (`it links two tickets on the tracker: ABC-2
blocks ABC-1`), and so does the result, from both ends (`The link was made: ABC-2 blocks ABC-1
(ABC-1 is blocked by ABC-2).`). `ticket` is always named, never the workspace's, so that a card
cannot say a link of a ticket it does not name; `other` is a ticket of the same tracker, not the
ticket itself.

- **On Jira**: `link_types` is `acli jira workitem link type --json`, which names the site's types
  only (`{"issueLinkTypes": [{"name": "Blocks"}, …]}`); each is listed with Jira's own wordings for
  its standard types, Blocks, Cloners, Duplicate and Relates (`blocks (is blocked by) [Blocks]`), and
  by its name alone otherwise (`- Escalates`). `link` finds the kind among the outward wordings (or a
  type's name: `ticket` is on the outward end), then the inward ones (`ticket` is on the inward end),
  in any case, and runs `acli jira workitem link create --out <the item the outward wording points
  at> --in <the other> --type <the type's name> --yes`: `A blocks B` is out B, in A. On a real site
  (#520), `--out A --in B --type Blocks` made Jira's page and its JQL say `A is blocked by B`
  (`issue in linkedIssues(A, "is blocked by")` is B), though acli printed `A Blocks B`: its message
  is not the direction. A kind the site does not have is refused before the user is asked, naming
  the ones it has (`"devours" is not a link type of example.atlassian.net: its kinds are blocks, is
  blocked by, relates to, …`). `unlink` reads the links of `ticket` (below), finds the link to
  `other` of that type with `ticket` at that end and deletes it by its id (`link delete --id <id>
  --yes`, which takes ids and not items); none is refused, saying the item's links. A parent
  (`parent of`, `sub-task of`) is refused on Jira: `acli jira workitem edit` has no flag for a
  parent, only `workitem create --parent` has.
- **On GitHub**: `parent of`, `sub-task of` (also `sub-issue of`), `blocks` and `blocked by`, through
  `gh api repos/<owner>/<name>/issues/<n>/sub_issues` and `…/dependencies/blocked_by` (a
  `--method POST`, a `DELETE` to unlink), with the id of the issue that the endpoint takes, read
  with `gh api repos/<owner>/<name>/issues/<n>`. No other relation exists in its API (a pull
  request closes an issue with `Closes #n` in its description, which is `forge edit`): the other
  kinds are refused, naming that.
- **`show` lists the links** of a Jira work item, after its comments: `Links (2):` and a line each,
  `- is blocked by ABC-2 (In Progress): Add search`. They are read in the same `acli jira workitem view
  <KEY> --json --fields summary,status,description,comment,issuelinks,attachment,assignee,parent,*navigable` as the ticket and kept with it in
  the 30 s cache, so a cached `show` runs nothing and still lists them; a write drops the cache. A
  write that names a link (`unlink`) reads `--fields issuelinks` alone. `link list --key <KEY> --json`
  is not used: it gives only `{"issueLinks": [{"id", "outwardIssueKey", "typeName"}]}`, the key `null`
  when the item is the outward one, so it
  cannot name the other item. Each of `issuelinks` is `{id, type: {name, inward, outward},
  inwardIssue, outwardIssue}`, one of the two null, the field holding the other item, and **it
  reads with the wording the field is named after**, as Jira's page says it (#520): on A,
  `outwardIssue: B` is `A blocks B` (the outward wording) and `inwardIssue: B` is `A is blocked by
  B` (the inward one). Measured on a real site: a link made with `--out A --in B --type Blocks` is
  on A `inwardIssue: B` and on B `outwardIssue: A`, and Jira says B blocks A. Web links are not
  among them and are not listed. GitHub's sub-issues are not listed yet.
- **Comments**: `comment_edit` and `comment_delete` change only a comment Flottille recorded by its
  id as posted by an agent (`posts`, "What Flottille posts is recorded", `forges.md`; on Jira the id
  is read right after the post, never later by its words), found by the id that
  `show` with `detail full` prints after its author (`[comment 10100]`, GitHub's `issuecomment-501`);
  any other comment, a person's or another tool's, is refused whatever its author's name, and a
  comment that cannot be found among the newest ones is said; both before the user is asked, and
  checked again right before the write. On Jira, `acli jira workitem comment
  update --key <K> --id <id> --body-adf <file>` (the text as ADF, as for `comment`; `update`'s
  `--body-file` takes plain text only) and `comment
  delete --key <K> --id <id>`; on GitHub, `gh api repos/<owner>/<name>/issues/comments/<id>
  --method PATCH -f body=<text>` and `--method DELETE`. An edit replaces the record of the id with the
  new words, so that the comment stays the agent's and has one record; a delete drops it.
- **Replies** (#934, #1068): `reply {ticket, comment, body}` answers any comment of a ticket, an
  agent's or a person's, found by the id that `show` with `detail full` prints after the author of
  **every** comment (`[comment 20000]`, GitHub's `issuecomment-500`); `comment_edit` and
  `comment_delete` still take an agent's own alone. It is recorded as an agent's comment like
  `comment` (one record of its id), judged by the gate as a comment, and a comment that is not
  there is refused before the user is asked, checked again right before the write.
  - **GitHub** has no threads on an issue: a reply is a new comment that says whom it answers and
    quotes it (the first 500 characters): `gh issue comment <n> --body` of `> @alice wrote:`, the
    quoted lines, a blank line and the reply. The `@alice` notifies its author (a deleted user has
    no login: `> A deleted user wrote:`, no mention).
  - **Jira Cloud** has threaded replies, one level deep, as the user's own Reply makes: the reply
    goes **under** the comment, in its thread. It is `POST /rest/api/3/issue/<key>/comment` with
    `{"body": <ADF>, "parentId": <number>}`, **no quote and no "wrote:"**, by the daemon with the
    project's tracker entry (the one `log_time`, `worklogs` and `edit` with `fields` use; the
    secret goes to the tracker's site alone and is in no argument, log, error, event or card).
    `parentId` is the comment answered, or, when that comment is itself a reply, **the first comment
    of its thread** (Jira refuses a reply to a reply with `Parent comment not found`): it is read
    from `GET /rest/api/3/issue/<key>/comment`, whose comments each carry a reply's `parentId`
    (a number, beside `id`, `author`, `body` and `created`; the field is not in the published v3
    schema, the maintainer read it on a real site from a reply made in Jira's UI). The answer is
    the reply's Markdown as an ADF document, and Jira answers the new comment's `id`, recorded
    as the agent's. `acli jira workitem comment create` has no way to name a parent, so `acli`
    posts no reply.
  - **Without the entry** (the tracker names none, or the vault does not hold it) a Jira `reply` is
    **refused before anything is asked or run**, saying it needs the entry and how to set one (or
    to ask the user for it, `vault ask`); it never falls back to a separate comment.
  - **The card** says the comment answered (its id, its author and its first 500 characters), the
    answer, that it goes through Jira's API with the project's tracker key, and who is notified when
    the answer mentions someone. The comment named is the one the answer goes under: for a reply
    to a reply, the first comment of the thread, read as the post reads it. The card is rebuilt when the user allows the call, and a comment
    edited since is not answered: it is refused as what the call does having changed. A comment
    that cannot be read when the card is built gets no card, it is refused.
  - **`show` with `detail full` draws the threads** of a Jira work item: each reply under its
    comment, indented, with its id (`[comment 20001]`); a reply whose parent is not among the
    comments read stands in the list and says whom it answers (`a reply to 20000`). The threads
    come from the REST read above, so they are drawn when the project has the entry; without it
    the comments are listed flat, as `acli`'s view gives them (its comments are not known to carry
    `parentId`). A read that fails is said under the comments, not hidden.
  - **A comment not for everyone is not answered**: a Jira comment whose `visibility` (a role or a
    group, as Jira's REST gives it) is set, or whose `jsdPublic` is `false` (a Service Management
    internal note), is refused, saying so, with nothing written: the reply would stand in the open
    under it, and the call carries no visibility. On GitHub a hidden comment (`isMinimized`) is
    refused too: quoting it would show it again. Refused before the user is asked, and again right
    before the write.
- **Mentions** (#1068): on Jira an `@Name` written in an ADF text stays text and notifies no one;
  only a `mention` node with the account id does. In a Jira `comment`, `comment_edit`, `reply`,
  `log_time` comment, and `create` and `edit` description, `[@Display Name](mention:<accountId>)`
  (or its reference form, `[@Display Name][x]` with `[x]: mention:<accountId>`) becomes
  `{"type": "mention", "attrs": {"id": "<accountId>", "text": "@Display Name"}}` (`people` gives
  the account ids; the conversion is the same as the rest of Jira's text, `adf::from_markdown`).
  A `mention:` whose id is not an account id (24 hexadecimal digits, or `<number>:<uuid>`) is
  refused before the user is asked.
  - **Each account is looked up on the site** with the project's entry (`GET
    /rest/api/3/user?accountId=`, signed as the rest of the REST calls): an id the site does not
    know is **refused before the card**, `nothing was written`, and the name Jira returns is the
    one the node carries (the text the agent wrote is its own, Jira's notifies). **The card says
    who is notified**, by the name Jira returns and the id (`It mentions Ana Example (5b10…), Ben
    Sample (7120…), who are notified`), whatever the text says.
  - **Every path with a mention goes through the REST API with the entry, never `acli`** (that
    `acli` keeps a mention node is not confirmed): a `comment` (`POST …/comment`), a `reply`, a
    `comment_edit` (`PUT /rest/api/3/issue/<key>/comment/<id>`), a `log_time` comment (its
    worklog), an `edit` description (`PUT /rest/api/3/issue/<key>` with `fields.description`;
    the title, assignee and labels of the same call still go through `acli`, and an edit with
    only the description does not call `acli` at all) and a `create` (`acli` creates the work
    item **without** a description, then the description is set with the same `PUT` in the same
    action; if that `PUT` fails the answer says the work item exists with no description). Without
    the entry, any of them is **refused before it is asked**, saying it needs the entry (and
    `vault ask`), never posted without its mention. A text with no mention goes as it did.
    These paths need no signed-in `acli` of their own: a comment with a mention is posted with
    `acli` signed out (a `reply` and a `comment_edit` still read the work item through `acli`
    first).
  - **What the agent posted is recorded by the id Jira answers** (a comment, a reply, an edited
    comment), so it is still the agent's when read back, whatever Jira shows for the mention. A
    description is recorded by its words, the names being Jira's own, as a read gives them.
  - **The agent is told, and can find the account id** (#1127): the `body` field's description
    gives the form (and `@login` for GitHub), and `people`'s (`query`) says it gives each person's
    account id. `people` says the account id of every person (`Ana Example (ana@example.org),
    account id 5b10…`, once when it is already how they are named), and `show` with `detail
    full` says the author's account id on each Jira comment's line (`[comment 20000, author
    account 5b10…]`), and a comment that mentions people says whom, with their account ids
    (`mentions @Ada Lovelace (account 5b10…)`), so an agent answering someone can mention them.
  - **A person seen nowhere yet is searched on the site.** `people {query, ticket?}` on Jira also
    asks the site, with the project's tracker entry (REST, signed as the rest of the calls, the
    secret in no argument, log nor answer): with a `ticket`, `GET
    /rest/api/3/user/viewissue/search?issueKey=&query=` (only the people who can see it, what
    Jira's own picker offers, so a mention reaches someone who can read the ticket), else `GET
    /rest/api/3/user/search?query=`. A deactivated account and one with no account id are left
    out. Each line gives the name, the account id and the e-mail when Jira shows it; people of the
    same name are all listed, never one chosen silently. What `acli` shows (the assignees) comes
    first and is not repeated. **With a `ticket` the answer is the site's alone**, an assignee
    matching the query who cannot see the ticket not being listed under a header that says who can.
    `maxResults=50` is sent, and a full page says so (`there may be more on the site, narrow with
    query`). **A person found on the site is named by account id for `assignee`**: `edit` finds a
    display name among the assignees `acli` shows only (below), so the answer's closing line says
    so, and gives the account id as the way to name them. Without the entry, or when the site
    cannot be reached, `people` answers from the assignees and says so (`Only the assignees were
    searched, not the site: …`, with how to set the entry), and claims no ticket filter. No query:
    no search (Jira's takes words).
  - A mention reads back as its name, `@Display Name` (#1126, which answers the open question of
    #1093: the form the agent writes, `[@Display Name](mention:<accountId>)`, put an id in every
    text read, where a person's name was wanted); **the account id stays beside the text**, on the
    comment's `mentions` line of `show` and in the structured form of `workspace.ticket`
    ("A review reads Jira" below), and `people` gives the ids to write one with. GitHub is
    unchanged: an `@login` notifies, and a `mention:` link is left as a link. A raw ADF given in `fields` is the agent's own document: its mention nodes are not
    looked up, except those of `fields.description`.
  - Not confirmed against a real site (the fake follows the shapes above): that a `mention` node
    in the body of `POST …/comment`, of the comment's `PUT`, of a description's `PUT` and of a
    worklog notifies the person, and what `GET /rest/api/3/user?accountId=` answers for an
    account of another site or a deactivated one (a `404` is taken as unknown), and what `GET
    /rest/api/3/user/search` and `GET /rest/api/3/user/viewissue/search` answer for the entry's
    account (the fake follows Jira's documentation: an array of users, `active`, at most
    `maxResults`; whether the second needs more than the entry's account has is unknown).
**Measured on a real Jira Cloud site**: the shapes of `link type --json`, `link list --json` and
`view --fields issuelinks` above, `link delete --id <link id> --yes`, and `comment list --key <K>
--json`, whose comments each carry their `id` (their `body` plain text). The view's comments are
taken to carry their `id` too, as in Jira's REST.

### Types and assignment

Seen in daily use: an agent guessed a work item type in the user's language (`Tâche`), Jira
refused it, and the new work item went to the project's default assignee.

- **`types {project?}`** lists a Jira project's work item types, with `acli jira project view
  --key <P> --json` (not `workitem create --generate-json`, which describes the creation form and
  not the project), after the site check; the project is left out when the tracker has one. The
  list is kept five minutes per site and project, in the daemon's memory. A type that is a
  sub-task is said so (`Sub-task (a sub-task)`). On GitHub the answer is that issues have no
  type; `gh` lists no issue types that Flottille reads. The `create` description tells the agent
  to read them when unsure.
- **A `create` refused for its type**: when `acli` ends with an error and a `type` was given, the
  project's types are read (the same call) and, if the type named is none of them (any case), the
  answer is `"Tâche" is not a work item type of ABC: its types are Task, Bug and Story; nothing
  was written; …` with `acli`'s own line. If the type is one of them, `acli`'s line is the answer,
  as before: Flottille does not read an error's wording to find its cause.
- **Required fields and `fields`** (#1042): seen in daily use, a Jira project whose Bug type
  requires two select custom fields (a severity and a reproduction rate) refused every creation
  of one, and the agent fell back to a Task. `create` and `edit` take `fields`, an object passed
  to `acli` **as given**: a creation puts it in the `additionalAttributes` of its JSON definition
  (`workitem create --from-json`, like a sprint's field and a version, with the type that JSON
  needs), an edit through Jira's REST API (`PUT /rest/api/3/issue/<key>` with `{"fields": {…}}`, #1067),
  run before the flags that set the title, the description, the labels and the assignee: `acli`'s
  `workitem edit --from-json` reads **no** `additionalAttributes` (it answers `json: unknown field
  "additionalAttributes"`, which the first version of this edit, written to the creation's
  shape, met on a real site on every call), so an edit never goes through it. Keys are a field's id (`customfield_10042`) or a system field's key,
  values are Jira's (a select `{"value": "Major"}`): there is no model of the fields' kinds, so
  every field `acli` or Jira accepts is reachable. A name is not resolved to an id: Jira's REST
  takes ids, and `acli` lists no create metadata (`project view` has `issueTypes` names only), so
  a type's fields are listed by `fields` from Jira's REST API ("Fields of a type", below) and
  `types` points to it. A creation `acli` refuses with a message holding `required` answers
  `acli`'s own words (the field's name, the values it allows, when Jira says them), `nothing was
  created`, the fields the type requires and `fields` does not set by name and id when the
  project's tracker key lets them be read, and how to fill each in `fields`; it is not tried
  again. An edit's call is made by the daemon with the project's tracker entry, the one `log_time`,
  `worklogs` and `fields` use (the same client; the secret goes to the tracker's site alone and is
  in no answer, "Logging time"): without one set, `edit` with `fields` is **refused before
  anything is asked**, saying it needs the entry and how to set one (or to ask the user for it,
  `vault ask`), never a Jira that did not refuse. An edit whose fields Jira refuses writes
  nothing, says Jira's words and `nothing was written`; one whose fields were set and whose flags
  `acli` then refused says what was set (its fields, its parent, its fix version). A call Jira
  may have applied (a time-out, a connection that broke after the request) says the change is not
  confirmed and to check the work item, never `nothing was written`. The card says each field and
  its value, and that the change is written through Jira's API with the project's tracker key. Refused
  before anything is asked: `fields` on GitHub, on an action other than `create` and `edit`, with
  `fixVersions` beside `milestone` or `remove_milestone`, or on a `create` without `type`; the
  other refusals of an edit (`assignees`, `reason` on Jira; `assignee` on GitHub) are not skipped
  because the edit also sets fields, a parent or a version. `fixVersions` replaces every fix
  version the work item has.
- **`assignee`** on Jira `create` (`--assignee`) and `edit` (`--assignee`; `assignee: null` is
  `--remove-assignee`): `"me"`, an email or an account id, **as `acli` takes them**. `me` is the
  user the agent works for, sent as `acli`'s `@me` (`"@me"` is taken too), which `acli` resolves
  itself (`acli jira workitem create --help`: "Use '@me' to self-assign"), so Flottille reads no
  account and no credential for it. An account id is 24 hexadecimal digits or `<number>:<uuid>`.
  **Anything else is a name to find** (#795): seen in daily use, an agent gave the user's display
  name, and `acli` refused the whole creation (`invalid format for assignee email: mail: missing
  '@' or angle-addr`). `acli` cannot look a user up, so the name is found among the assignees of
  the project's newest assigned work items (`acli jira workitem search --jql 'project in (…) AND
  assignee is not EMPTY ORDER BY updated DESC' --fields key,assignee --json --limit 100`, which
  `tickets people` lists: `assignee.displayName`, `accountId`, `emailAddress`, assumed from
  Jira's REST shape as for `view`), after the user allowed the call and before `acli` is run, the
  account id (else the e-mail) is what `acli` is given, and the answer says `Assigned to Anne
  Example (anne@example.org).`; a name that is nobody's of them, or several, is refused, and **so is a part of a name** (these
  are not all the site's people: `did you mean Ben Sample (…)? name them whole`; `docs/tools.md`,
  "People"), nothing written. A person no work item is assigned to is not found: the agent gives
  their e-mail. A blank assignee is no
  assignee on a `create` and is refused on an `edit`; a `null` one is told from a missing one (a blank is never a removal). On GitHub it is
  `assignees` (`edit`, `--add-assignee`, `me` sent as `gh`'s `@me`); `assignee` there is refused,
  and on `comment`, `close`, `reopen` and `status` on both trackers.
- **An assignee the site does not know**: a `create` `acli` refuses while it names an assignee
  answers `acli refused the creation assigned to "bob@example.org": … User not found for email:
  …; nothing was created`, asking the agent to ask the user before creating it without one: it is
  never tried again without its assignee. `acli jira workitem edit` is a bulk command: with an
  unknown assignee it ends with 0 and prints `✗ Failure: ABC-1 can't be edited: unexpected error,
  …` (measured), so an edit whose output holds a `✗` line is said as not done, with that line and
  its assignee.
- **Nothing is assigned by default**: the user is assigned only when the agent asks for `"@me"`;
  the tool's description says that a tracker may assign a new work item itself.
- **The card** of a ticket write says the assignee, the sprint and the parent in words (`It
  assigns it to you` for `me`, `It assigns it to ana@example.org`, `It removes the assignee`, `It
  puts it in sprint "Sprint 42"`, `It puts it under ABC-10`); each is a write judged as before.
- **Labels on Jira**: `create` `--label a,b`; `edit` `--labels a,b` (which adds to the work item's
  labels, measured) and `--remove-labels c`. The card says them (`It adds the labels bug, p1`,
  `It removes the labels wontfix`). A label holding a comma is refused before anything is asked
  (`acli` and `gh` take labels separated by commas and would split it), and a blank one is left
  out, on GitHub as on Jira, with flags or in a JSON definition.
- **Assumed**, as the other shapes of this page: `project view --json` prints Jira's REST
  project, with `issueTypes[].name` and `.subtask`. Its page gives flags and no output, and it
  could not be run (a call to a site). The maintainer checks it with one `tickets {"action":
  "types"}` on their work machine; a different shape answers `acli did not list the work item
  types of ABC (no issueTypes)`, and the fix is in `work_item_types`.

**`acli` lists no work item's transitions** (its commands,
<https://developer.atlassian.com/cloud/acli/reference/commands/jira-workitem/>, have no listing
and no way to call Jira's REST API, and `view` has no transitions field), and Flottille provides
no login of its own to call Jira's REST API with. What `acli jira workitem transition --status`
does is ask Jira for the work item's transitions and take the one that leads to the status named,
so **that is the judge**: a status is never refused because no work item is in it. Each of the
three first reads the work item's own status, `acli jira workitem view <K> --json --fields status`
(its name and `statusCategory.key`: `new`, `indeterminate`, `done`). **One status is attempted,
never several in turn**:

- `status` hands `acli` the name asked, as it was written. A work item already in it (any case)
  answers `ABC-1 is already in To Do; nothing was written.`;
- `close` on a work item already in a `done` category answers `ABC-3 is already closed: it is in
  Done; nothing was written.`. Otherwise the status is chosen among the `done` ones seen on the
  project's work items (`acli jira workitem search --jql 'project = "<P>" ORDER BY updated DESC'
  --fields key,status --json --limit 200`): the only one seen; else, of several, the one named
  `Done` (any case); else, none seen, `Done`. Several and none named `Done` are refused, nothing
  written, saying them and asking for `status` with one of them (a project may have `Won't do`
  beside `Done`, and which one is meant is not for Flottille to try);
- `reopen` on a work item that is not in a `done` category answers `ABC-1 is already open: it is in
  To Do; nothing was written.`. Otherwise the same rule with the `new` category and `To Do`. A
  started (`indeterminate`) status is never taken for it.

**What is said is what the status read back says.** `transition` is a bulk command (it has
`--ignore-errors`), so it may end with 0 on a transition it did not take, and it may be cut or
killed on one it did. After it, the work item's status is read again, once, and compared (any case)
with the one attempted: if it is that one, the work item `was closed`, `reopened` or `moved to` it,
named as Jira spells it and not as the agent wrote it; if it is not, the answer is `ABC-1 was not
moved to Done: it is in To Do`; and if it cannot be read, `it is not known whether ABC-1 was moved to
Done`, asking to look at its status before asking for it again. `nothing was written` is said only when `acli` refused (it ended
with an error of its own, with its first line) or when the status read back is the old one. When
`acli` refuses, the statuses seen on the project's work items are said as seen, which does not say
where the work item can move: `acli could not move ABC-1 from To Do to Blocked: …; nothing was
written; move it with status, naming a status; seen on ABC's work items: To Do and Done (that does
not say where ABC-1 can move)`.

This is a known limit: `Done` and `To Do` are Jira's names for its default workflow, attempted only
when no work item shows the project's, and a workflow whose `Done` is not of the `done` category
would be moved to it. The list of the statuses a work item can move to now waits for `acli` to give
it. **Assumed**, from the same pages, which give flags and no output: `--status` is matched by Jira
or `acli` without regard to case; `create --json` prints the created work item with its `key`; a
create with no `--type` takes the project's default type; a refused transition ends with a non-zero
code.

### Fields of a type

Seen in daily use: an agent creating a work item whose type requires custom fields (a severity,
steps to reproduce) could not find their ids, and asked the user to look them up. `tickets fields
{kind?, project?}` lists them, and `show` with `detail full` shows what an existing work item of the
type holds.

- **What `acli` can say.** Its reference
  (<https://developer.atlassian.com/cloud/acli/reference/commands/jira-field/>) lists `jira field`
  with `create`, `delete` and `cancel-delete` only, and `jira project view` (<https://developer.atlassian.com/cloud/acli/reference/commands/jira-project-view/>)
  prints a project, not the fields of its types; `jira workitem view`
  (<https://developer.atlassian.com/cloud/acli/reference/commands/jira-workitem-view/>) takes
  `--fields` (`*all`, `*navigable`, any field) and prints one work item's. So `acli` cannot list the
  fields of a type, and the listing is read from Jira's REST API; `show` is `acli`'s.
- **`fields` reads the create metadata** with the tracker's key (`docs/vault.md`, "Feature
  keys"), through the client `log_time` and `worklogs` use ("Logging time", "Reading
  worklogs"): `GET /rest/api/3/issue/createmeta/<project>/issuetypes` (`issueTypes[]`: `id`,
  `name`, `subtask`; custom types come with the built-in ones), then, for the type asked,
  `GET …/issuetypes/<id>` (`fields[]`: `fieldId`, `name`, `required`, `schema.type` and
  `schema.items`, `allowedValues[]` whose `value` or `name` is said), page by page (`startAt`,
  `maxResults` 200, `total`, five pages at most). These shapes are those of Jira Cloud's REST
  documentation (<https://developer.atlassian.com/cloud/jira/platform/rest/v3/api-group-issues/>,
  "Get create metadata issue types for a project" and "Get create field metadata for a project and
  issue type id"). A type is found by its name in any case; one the project has none of is refused
  naming its types. Without a `kind`, each type's fields are read (30 types at most) and its required ones said, a
  sub-task marked. `summary`, `project` and `issuetype` are left out: every creation says them.
- **The same refusals as `log_time`** when the project has no entry, one it does not see, or one
  without a username (`docs/vault.md`): how to set one, the window's Settings first. The secret goes
  to the tracker's site alone and is in no answer, log or error (the client masks it out of what
  the site said, as `worklogs` does). A site that answers an error is said with its status.
- **A refused creation names the fields it lacks.** A creation `acli` refuses with `required` in
  its words keeps them, and adds, when the entry lets the metadata be read, `Bug requires, and
  fields does not give: Steps to reproduce (customfield_10101)`, with the values each allows
  (`Severity (customfield_10100: Minor, Major)`), the fields the call gave left out. When it cannot
  be read, the refusal says what it said before and points to `fields`. Nothing is created and
  nothing is tried again. An `edit` refused for a field says the same words as before: the work
  item's type is not read for it.
- **`show` with `detail full`** lists the custom fields (`customfield_…`) of a Jira work item that
  hold a value, one line each, from the read `show` makes already (`--fields …,*navigable`): the
  id, the name when the output carries Jira's `names` map, and the value: a text, a number, an
  option by its `value`, a user by its `displayName`, a list joined with commas, a document as
  text, each cut at 500 characters and masked. A field without a value is left out, and the
  sprint field is the sprint's, said under `Sprint:`. **Assumed**, as every shape of this page:
  `acli` prints Jira's REST work item, whose `fields` hold the custom fields; the reference does
  not say it prints `names` (the work items of a search were seen with `names: null`), so the name
  is likely missing and the id, with the value, is what is shown. The maintainer checks it with `show … detail
  full` on a work item of their site; a different shape shows as no `Custom fields` line, and the
  fix is in `fields::held_in`.
- **GitHub**: `fields` answers that an issue has no custom fields and names what it has: labels,
  assignees, a milestone and a type when the repository has issue types. Nothing is asked of `gh`.

### Parents and sprints

Seen in daily use: an agent writing a Jira work item for the user could not choose its sprint nor
give it a parent, and the user did both by hand. What `acli` 1.3.39 can do decides what Flottille
does (#362):

- **A parent at `create`**: `parent`, a key of the tracker (any case, kept in upper case),
  `--parent <key>`: an epic, or the parent of a sub-task. Measured: a task created with `--parent`
  on an epic's key is under that epic. `acli jira workitem edit` has no parent, so **`edit` with
  `parent` (#1067) is a `PUT /rest/api/3/issue/<key>` with `{"fields": {"parent": {"key":
  "<parent>"}}}`**, through the tracker's entry as `edit` with `fields` is, and judged as `edit`
  is today (the gate); without the entry it is refused before anything is asked. A `link` of
  kind `parent of` is refused as before.
- **`sprints {project?, board?}`**, a read: the project's boards (`acli jira board search
  --project <P> --json`, Jira's agile page `{"values": [{"id", "name", "type"}]}`, as a real site
  printed it), the one named alone when `board` names one (its name or its id; `board` on any
  other action is refused), and for each its
  active and future sprints (`acli jira board list-sprints --id <N> --state active,future
  --json`), one line each: `- Sprint 42 [id 42], active, ends 2026-11-20`. A board without
  sprints is said in `acli`'s words (`✗ The board does not support sprints`, measured on a simple
  board). On GitHub the answer is that issues have no sprint.
- **A sprint at `create`**: `sprint`, an open sprint of the project's boards by its name (any
  case) or its id, **found before the user is asked**, with the site's Sprint field (below), so
  that the card names the sprint as the site does, with its board (`It puts it in sprint "Sprint
  42" (board "ABC board")`, for an agent that gave `42`). One that is not open, a name two boards
  share (asking for its id), and a site whose Sprint field is not known are refused then, nothing
  asked. Once allowed, the sprint is read again (it may have closed meanwhile). `acli` sets a
  sprint only through a custom field, and a custom field only from a JSON definition (`create
  --from-json`, `additionalAttributes`), which takes no other flag (measured: `--assignee`
  alongside is ignored) and no `@me` (measured: `User not found for email: @me`). So a creation
  in a sprint writes the whole work item as JSON, in a private file as a description is
  (`projectKey`, `summary`, `type`, `description` as ADF, `labels`, `parentIssueId`, which takes a
  key as measured, and `additionalAttributes: {"<the Sprint field>": <the sprint's id>}`), and
  sets its assignee right after with `edit --assignee`; if that edit fails, the answer says the
  work item was opened **without its assignee** (`The ticket ABC-11 was opened in ABC, in sprint
  "Sprint 42", without its assignee: …; acli did not assign it to "…": …; it exists with no
  assignee`).
- **A creation `acli` answers without the new key** (on either path) is no success: the answer
  says that it is not known whether it was opened, which of its sprint,
  parent and assignee may not be set (in a sprint, the assignee was not set: its edit needs the
  key), and to look at the project before creating it again, with `acli`'s own words. The JSON definition has no default type (measured:
  `no value given for required property type`), so **a `sprint` without `type` is refused before
  anything is asked**.
- **The Sprint field** is a custom field whose id is the site's own (`customfield_10020` on many
  sites). `acli` lists no field (`acli jira field` creates, updates, deletes and restores one), so
  it is found where it shows: `acli jira workitem search --jql 'project in (<the tracker's>) AND
  sprint is not EMPTY ORDER BY updated DESC' --fields key,summary --json --limit 1`, then `acli
  jira workitem view <K> --json --fields '*navigable'`, the field whose value is Jira's list of
  sprints (`[{"id", "name", "state", "boardId"}]`). It is kept for the daemon's life, by site.
  When no work item of the tracker's projects has been in a sprint yet, a creation in a sprint is
  refused saying so, nothing written: the user puts the first one in its sprint on the board.
- **Moving an existing work item to a sprint is refused** before anything is asked: `acli's
  workitem edit takes no sprint (it sets no custom field) …`, and `acli jira sprint` creates,
  updates, deletes, views and lists the work items of a sprint. The former `sprint` action, which
  was always refused, is gone.
- **`show`** says a Jira work item's assignee (`Assignee: Anne Example`, `nobody`), its parent
  (`Parent: ABC-10 Sign-in`) and its sprint (`Sprint: Sprint 42 (active)`: the active and future
  ones, or the last closed one), read in the same view as the rest (`--fields
  …,assignee,parent,*navigable`: `*navigable` brings the Sprint field, whatever its id; measured,
  `attachment` is not among the navigable fields and stays asked by name).
- **Not measured**: the maintainer's test site has no board with sprints (its only board is a
  simple one, and JQL answers `field 'sprint' does not exist`), so the shape of `list-sprints
  --json` (taken as the same agile page as `board search`, or a bare list), the Sprint field's
  value, and a `create --from-json` holding it are **assumed**, from Jira's REST API. The
  maintainer checks them on a site with sprints: `tickets sprints`, then a `create` with
  `sprint`.

### Milestones

Seen in use: an agent asked to group tickets into two milestones could not (#758): the tool
created and edited an issue and knew nothing of milestones, so it offered labels `v0.1` and
`v0.2`, or asked the user to make them in the browser. On GitHub a milestone is how a set of
tickets becomes a release with its progress bar. What `gh` can do decides what Flottille does:

- **`gh issue` names a milestone by its title and makes none**, so the milestones themselves are
  `gh api` calls on the tracker's repository (`repos/<owner>/<name>`, from the tracker the project
  declares, never from the agent's arguments), with `--hostname github.com` as every call is made
  against the host the declaration was checked against. `milestones {state?}` reads `…/milestones?
  state=<open|closed|all>&per_page=100 --paginate` (a page after another: the answer is read as
  the stream of lists `gh` prints, whichever form it takes), `milestone_create` is `--method POST
  -f title=… [-f description=…] [-f due_on=<day>T00:00:00Z]`, `milestone_edit` is `--method PATCH`
  of `…/milestones/<number>` with the `-f` fields it changes. Each `-f` is one argument: no text of
  an agent is spliced into anything.
- **A milestone is named by its title, else its number**, and found in the repository's list of
  every state first (a closed one takes a ticket too). The title found is what `gh issue create`,
  `edit` and `list` are given (`--milestone`), which is why a number the agent gave works where
  `gh` takes names only. A title written otherwise than the milestone's is found too, the exact one first.
- **One that does not exist is refused, listing those that do** (`there is no milestone "v9" in
  acme/app (its milestones are v0.1 (#1, open), v0.2 (#2, open)); nothing is created implicitly:
  milestone_create makes one`), **before the user is asked** where it is a write (`prepared`, as a
  Jira sprint is), and again when the write is done, the list being read again then.
- **A title is used once**: `milestone_create`, and a `milestone_edit` that renames, are refused
  naming the milestone that has the title (case ignored, closed or open: GitHub's own rule).
- **`due` is a day** (`YYYY-MM-DD`, a calendar day: `2026-02-30` is refused), sent at midnight UTC.
  `milestone_edit` needs `milestone` and one of `title`, `description` (empty to empty it), `due`, `state`; `state` is
  `open` or `closed`; `milestone_create` takes no `state` (a new milestone is open). A `due` or a `description` of a ticket's action, a `remove_milestone` off an
  `edit`, a `milestone` off `list`, `search`, `create`, `edit` and `milestone_edit` is refused,
  naming the actions that take it. `milestone` with `remove_milestone` is refused: a ticket is in a
  milestone or in none.
- **The request** says the milestone as the repository names it (`It puts it in the milestone
  "v0.1", due 2026-12-01`, `It changes the milestone v0.1 (#1, open)`, `It closes it`, `It takes
  it out of its milestone`, `Its due date: 2026-12-31`), beside the title and the description as
  the other writes show them; a milestone's description is read by the gate as a body is (a secret
  in it is base).
- **`list` and `search` with `milestone`** ask the tracker (`--milestone`): the rounds keep each
  ticket's milestone (`gh issue list --json …,milestone`, the title in the item's details), so a
  `list` answered from them shows it on each line (`- #5 open: … milestone: v0.1`), but the filter
  is `gh`'s own. A `search`'s kept answer is keyed by it. `show` reads it with the issue
  (`--json …,milestone`) and says `Milestone: v0.1` when there is one.
- **On Jira** a milestone is a version of a project ("Versions" below): `milestones`, `milestone`
  at `list`, `search` and `create` work there; `milestone_create`, `milestone_edit` and a
  `milestone` or `remove_milestone` at `edit` are refused, before anything is asked and nothing
  run, saying what `acli` cannot do.
- **Not measured against a real repository**: the shape of the API's answers (`number`, `title`,
  `state`, `due_on`, `open_issues`, `closed_issues`, `html_url`, the REST API's documented fields)
  and that `gh issue edit --milestone` takes a title. The maintainer checks them with `tickets
  milestones`, then a `milestone_create` and an `edit` in a throwaway repository.

### Versions

Seen as a gap of the milestones (#758): a Jira project's releases are its **versions** (a work
item's `fixVersions`), and an agent told to group work items toward a release had only labels. The
tool's words stay shared: a milestone on GitHub, a version on Jira (#764). What `acli` offers
decides what is done, **measured from its public reference** (Atlassian's pages of `acli jira`,
read on 2026-11-11, which show no `acli` version number; its changelog lists 1.3.15-stable as the
latest, and `workitem create-bulk` of 1.3.5 is described there):

- **No command lists, makes, releases, archives or renames a version.** `acli jira` has the groups
  `auth`, `board`, `dashboard`, `field`, `filter`, `project`, `sprint` and `workitem`; `project`
  lists, views, creates, updates, archives, restores and deletes **projects**; none of the pages
  mentions a version, a release or `fixVersion`.
- **No flag sets a fix version.** `workitem create` has `--assignee`, `--description`,
  `--description-file`, `--editor`, `--from-file`, `--from-json`, `--generate-json`, `--json`,
  `--label`, `--parent`, `--project`, `--summary`, `--type`; `workitem edit` has `--assignee`,
  `--description`, `--description-file`, `--filter`, `--from-json`, `--generate-json`,
  `--ignore-errors`, `--jql`, `--json`, `--key`, `--labels`, `--remove-assignee`, `--remove-labels`,
  `--summary`, `--type`, `--yes`. The JSON definitions' keys are not documented (`--generate-json`
  prints one); the sprint work found those of `create` on a real site (`docs/tickets.md`, "Parents
  and sprints": `additionalAttributes` sets a field outside the flags). `edit`'s JSON has **no
  `additionalAttributes`**: a user of the real `acli` reports `json: unknown field
  "additionalAttributes"` and that its template is a subset of `create`'s (Atlassian Community,
  "Atlassian CLI \"acli jira workitem edit\" cannot set custom fields, unlike \"create\"", May
  2026), and Atlassian's request to extend the editable fields (CLOUD-12876) was open when this
  was written.
- **`workitem search --jql` takes any JQL**, so `fixVersion = "<name>"` filters, and **`workitem
  view --fields *navigable`** (already asked, for the sprint) brings `fields.fixVersions`
  (`[{"id", "name", "released", …}]`, Jira's REST field).

What Flottille does with it:

- **`milestones {state?, project?}`**, a read: `acli jira project view --key <P> --json`, the call
  that already gives a project's work item types, **assumed to print Jira's REST project, which
  holds its `versions`** (`{"id", "name", "released", "releaseDate", "archived"}`): its page gives
  no output. Each project of the tracker, or the one `project` names alone (a version belongs to a
  project), is a section of lines, `- 1.1 open, due 2026-12-01`, `- 1.0 closed, released
  2026-10-01, archived`: `state` is `open` (the default) for the unreleased versions, `closed` for
  the released ones, or `all`. A project view with no `versions` is refused saying acli printed
  none for the project: the versions are read there and nowhere else.
- **`create {…, milestone}`** puts the work item in a version of the project it is made in (`project`,
  as for any creation), by its name (any case) or its id, found **before the user is asked**
  (`It sets its fix version to "1.1" (id 10001, ABC, unreleased, 2026-12-01)`). **What is written
  is the version that card named**: when the user allows the request, its card is made again and
  compared with the one they read, as an action's is, so a version renamed, or another that took
  its name, while the request waited is not written (the request waits again, its card naming `… (id
  10009, …)`), nor one that is gone. The card is the request's own, kept
  in the store: it holds after a restart of the daemon, and two requests in the same name are
  each checked against theirs. The name is kept as Jira holds it for the lookup, the JQL and the JSON, and masked only
  in what is shown. A version `acli` has no flag for is set from the JSON definition (`create
  --from-json`: `projectKey`, `summary`, `type`, `description` as ADF, `labels`, `parentIssueId`, and
  `additionalAttributes: {"fixVersions": [{"name": "1.1"}]}`, **assumed**: Jira's REST shape of the
  field, passed as `acli` passes the Sprint field), the same path as a creation in a sprint, so the
  same consequences: **`type` is required** (the JSON has no default type), a creation that has
  an assignee sets it right after with `edit --assignee`, and an answer without the new key says
  what was not done. A sprint and a version can be given together.
- **A creation is read back**: `acli` may end it with 0 and Jira keep no fix version, so the work
  item is read again (`acli jira workitem view <KEY> --json --fields fixVersions`), and the
  answer says what it holds: `The ticket ABC-12 was opened in ABC, in the version "1.1"`, or `…,
  but Jira did not set its fix version "1.1"` (with what the user does: set it in Jira), or, when
  the read fails, after the link, that the version was asked and could not be confirmed. It is never said to be in
  the version on `acli`'s word alone.
- **`list` and `search` with `milestone`** add `fixVersion = "<name>"` to the JQL (still
  confined to the tracker's projects: `project in (…) AND fixVersion = "1.1"`, the name quoted
  with its `"` and `\` escaped). The name is looked for in the project `project` names, else in
  every project of the tracker; with `project` the JQL adds `AND project = "<P>"`, so another
  project's version of the same name is not listed, and without it the filter is on the name alone
  (the same name in two projects lists both). The stored list of the rounds is not used for it. A
  line says `milestone: 1.1`; the search asks no `fixVersions` field (which fields `search` allows
  is not documented: `updated` and `created` were refused), so a line says the version that was
  asked for, since every item found holds it. **`show`** reads `fixVersions` with the work item and
  says `Milestone: 1.1, 2.0` (all of its fix versions) when it has some.
- **A version that does not exist is refused, listing those that do** (`there is no milestone
  "9.9" among the versions of ABC (its versions are 1.0 (id 10000, closed), 1.1 (id 10001, open));
  nothing is created implicitly, and acli makes no version: …`), before the user is asked where it
  is a write, as a GitHub milestone is.
- **Refused, with what to do instead**, before anything is asked and nothing run: `milestone_create`
  and `milestone_edit` (`none of acli's jira commands makes, changes or releases a project's
  version, and Flottille calls no Jira REST API for it: the user does it in Jira, on the
  project's Releases page`), and (`edit` with `milestone` or
  `remove_milestone` is no longer refused: it is `PUT /rest/api/3/issue/<key>` with `{"fields":
  {"fixVersions": [{"name": "<the version>"}]}}`, `[]` for `remove_milestone` (#1067), with the
  tracker's entry as `edit` with `fields` is; the version is found among those of the work item's
  project first, and one that does not exist is refused, `nothing was written`). A sprint's move
  is still refused (#382).
- **The writes are judged as every ticket write**: a `create` in a version is held in Ask and
  allowed in Full, and its card says the version.
- **Not measured**: no `acli` is installed where this was written, and no Jira was tried. Assumed:
  that `project view --json` prints `versions`, that `create --from-json` takes a system field such
  as `fixVersions` in `additionalAttributes` (it takes the Sprint field, a custom one), and the
  shape of `fixVersions` in a view. The maintainer checks them on their site: `tickets
  milestones`, then a `create` with `milestone` and `type`, then `list` with `milestone`. If `acli`
  refuses `fixVersions` in the JSON, the creation answers with its words and nothing else is done.

### Progress

Seen in use: the maintainer followed how the work advanced by refreshing the forge's milestones
page all day, while agents worked on their own (#801). Flottille already knows, for each ticket,
the workspace and the session on it, its pull request and its checks: a project's **Progress**
page shows each milestone with them. It is a tab of the project's page in the window, after its
other tabs, **Progress**, for a project that declares a tracker (the sidebar is for sessions). Opening
the tab reads it; leaving it drops what it held; back and forward return to it.

- **`project.progress {project}`** (`docs/protocol.md`), and the same as lines for an agent
  through `tickets` `progress` (a read, allowed as `milestones` is), gives, in one call, every
  milestone of the tracker (a GitHub repository's milestones of every state, a Jira project's
  versions), each with its tickets in their groups and, for each ticket, the workspaces linked to
  it and its pull requests with their checks. **The tickets, their states, the pull requests and
  their checks are what the items' rounds keep** ([`items.md`](items.md)): nothing of them is
  asked. The milestones are not in what the rounds read, so they are read by `project.progress`
  itself, **at most once per round of the tracker** (kept in the daemon's memory until the
  tracker's next round, or a minute before its first), and only while something asks. Two callers
  at once make one read: a project has one read in flight, and the second waits for it:
  - GitHub: `gh api repos/<owner>/<name>/milestones?state=all&per_page=100 --paginate`, the call
    of `tickets milestones`; a ticket is in a milestone when its item's `milestone` says its title
    (the rounds read it with `gh issue list --json …,milestone`).
  - Jira: `acli jira project view --key <P> --json` for each project of the tracker, the call of
    `tickets milestones`, then, for each version **not released** (and not archived), `acli jira
    workitem search --jql 'project = "<P>" AND fixVersion = "<name>" ORDER BY updated DESC'
    --fields key,summary --json --paginate --limit 10000`, its keys alone, **kept five minutes**
    across the rounds (a round of the tracker does not search each version again). A version whose
    search fails is listed with `read` false and the reason in `problem`: the other versions show.
    The rounds' own search
    is left as it was: whether `search` allows `fixVersions` among its `--fields` is not known
    (above), and a refusal would stop every round of the tracker. A released version is listed
    without its tickets, said on its row.
- **The groups**, whatever the tracker:
  - **GitHub** issues are open or closed, so the groups are derived: *To do* (open, nothing on it),
    *In progress* (a workspace linked to it, or a pull request on it merged; one closed unmerged
    is work dropped, it does not count), *In
    review* (a pull request on it open or draft), *Done* (closed). A repository that tracks its
    issues in a GitHub Project with a status field is not read for it yet.
  - **Jira**: the project's own statuses, the custom ones too, ordered by their status category as
    Jira gives it (`new`, `indeterminate`, `done`), then by name; a status whose category Flottille
    cannot read puts the work item under *Other*, last, which says so. A pull request open on a
    work item is a chip in its status's group.
  - The bar counts by category: done, in review (GitHub), in progress, to do, and *other* when
    there is one.
- **What ties a ticket to the work on it**: a workspace linked to it (`workspace.ticket`); the
  sessions working in such a workspace, which the window reads from its own list; a pull request
  on the branch of such a workspace, in one of its repositories; on GitHub, a pull request of the
  tracker's repository whose description closes it with one of GitHub's keywords (`Closes #12`,
  `fixes #12`, `resolves: #12`), read once the rounds read its description; on Jira, a pull
  request whose title or branch names the key as a word of its own (`ABC-12`, `feat/abc-12-…`).
- A milestone that changes on a GitHub issue is an `item.changed` whose `fields` hold
  `milestone`, so that the page reads again; so is any other `item.*` event of the project, and a
  workspace made or removed.

### What `acli jira workitem search` prints is assumed too

Its page (<https://developer.atlassian.com/cloud/acli/reference/commands/jira-workitem-search/>)
gives its flags (`--jql`, `--fields`, `--json`, `--limit`, `--paginate`) and no output. The
reading takes an array of work items in the shape `view` prints, or Jira's REST search object
(`{"issues": [...]}`), and reads `key`, `self`, `fields.summary`, `fields.status.name`,
`fields.assignee.displayName` and `fields.labels`. An item whose `self` names another site (not
the tracker's, nor an Atlassian host, as above) is left out and counted, as is one whose key is of a project the tracker does not declare; one
with no `self` is kept, since the search was of the signed-in site's projects. The maintainer checks it on their work machine
(`tickets list` from an agent of a Jira project); a different shape shows as an empty list.

**Which fields `--fields` allows is not documented**: the page above gives the default
(`issuetype,key,assignee,priority,status,summary`) and the example `key,summary,assignee`, and
nothing on the others; the page of `workitem view` takes any field name (`*all`, `-field`), which
`search` is not known to do. What is known comes from a real site: `acli jira workitem search`
answered `✗ Error: fields 'updated, created' are not allowed`, naming those two alone, so
`key`, `summary`, `status`, `assignee`, `reporter`, `labels`, `issuetype` and `priority`, asked in
the same line, passed. Those eight are what Flottille asks (`ITEM_JIRA_FIELDS` and the two other
searches, which ask fewer), and the fake `acli` refuses any other with that message. `updated`
and `created` are therefore not asked: the items read `fields.updated` and `fields.created` when
the output holds them, and a work item without them is listed without a date (the search's own
order, `ORDER BY updated DESC`, stays). `workitem view` is not run for the dates of a thousand
work items; if the maintainer finds that `acli` prints them under another flag, that is a
follow-up. A search prints only the fields asked (`key` alone prints `null` per work item), and
`workitem view K --fields updated,comment` gives `fields.updated` and `fields.comment.total`. A
round after the first searches `updated >= "-<minutes>m"` since its last, so **a work item it lists
changed**: a followed one is then read for its comments, and a followed one the window does not
list is not read at all. No search is sent for the followed items alone, and none asks `updated`. The maintainer checks the Tickets tab of a Jira project on their machine.

### Logging time

`acli` has no worklog command, so the daemon calls Jira's REST API itself, once the gate let the
call through: `POST https://<site>/rest/api/3/issue/<KEY>/worklog`, with the daemon's own HTTP
client (TLS with the system's certificates, a redirect never followed, since the credentials would
go with it, a call cut after 30 s).

```
tickets {action: "log_time", ticket: "ABC-123", duration: "2h 30m", started: "2026-11-06T09:00:00+01:00", body: "…"}
```

- **`duration`** is Jira's form: whole numbers of weeks, days, hours and minutes, each once and the
  biggest first (`1w 2d`, `2h 30m`, `45m`). It is sent as written and Jira applies the site's own
  working time; only for a start left out is it counted in Jira's default (a day is 8 hours, a
  week 5 days). **`started`** is an RFC 3339 time with its offset, sent in UTC; left out, it is the
  duration before the moment the worklog is logged (the card says so, since the user may take a
  while to allow it). **`body`**, optional, is the worklog's comment, Markdown converted to ADF as
  every Jira text is. **`ticket` is required**: the workspace's ticket is never taken for it, so that the card names the work item the user allows.
- **The token is the tracker's key** (`docs/vault.md`, "Feature keys"), set in the project's
  Settings, Tracker (**Account**, the Jira account's e-mail, and **Key**, a Jira API token), never
  a vault entry: it is the project's **Jira API access**, serving worklogs, replies, mentions, an
  `edit` with `fields`, and the site search of `people`; the request is `Basic` over
  `account:key`, the daemon reading the key itself for this one request. A project with no key, or
  a key with no account, is refused before anyone is asked, with a sentence that says how to set
  it: the project's Settings, Tracker, Key. **The window offers that way**: the refusal's
  `agent.tool_served` carries `setup: "time_logging"` (`docs/events.md`), and the conversation
  shows a line and a `Set up Jira API access` button that opens the project's Settings at
  Tracker. The key is in no card, result, log, event nor the store: what Jira answers is masked of
  it, and so is every error. A `401` from Jira to any call made with the key marks it refused,
  which its setting says, and a success clears it.
- **A change of the tracker says where the key goes**: when an agent's `project set_settings`
  sets a Jira site the project's tracker is not on, the card says `Jira API access with it: the
  project's tracker key will be sent to <site>`, and such a change, when the project has a key, is
  held for the user in every mode, **Full included**, and never reaches the judge: answered at
  once, the result coming later as a delivery, so that an agent cannot send the user's key to a
  host it chose. A change that keeps the site passes in Full as before; the window, the command
  line and an edit of the project's file are the user's own.
- **GitHub is refused with a sentence** (`GitHub issues have no time tracking`), and so are a
  duration or a start that is wrong, before anyone is asked.
- **It is a ticket write**, judged like `comment`: held in Ask, allowed in Full, and the card says
  the ticket, the duration and the start (`It logs 2h 30m on ABC-1, started
  2026-11-06T09:00:00Z`). The result says the worklog's id.
- `time_spent {}` (a read, never held) says how long the agents of the caller's session actually
  worked: **the sum of their turns** (`turn_usage`, each turn once whatever the models it used),
  the agents that worked at the same time each counted, never the time between the first and the
  last message. The agent proposes it to the user, who confirms or changes it; it never logs it
  alone. A turn whose agent reported no usage is not on record and not counted.
- **A worklog already logged is corrected, not added to**: `worklog_edit` and `worklog_delete`
  ("Correcting a worklog" below).
- The tests send the call to a fake HTTP server of this machine (`FLOTTILLE_TEST_JIRA_BASE`, read
  by a debug build only), with the daemon's in-memory keyring.

**The maintainer checks it on their Jira site**: one worklog logged on a real work item, with an
API token of their own: Jira Cloud's answer to a worklog written as above is not something this was
written against.

### Correcting a worklog

`log_time` only adds time. A wrong duration, a wrong day, a comment to change or a worklog logged
on the wrong work item is corrected with the id `worklogs` gives, through Jira's REST API as
`log_time` posts, with the same tracker key, the daemon using the secret itself
toward the tracker's site and no other:

```
tickets {action: "worklog_edit", ticket: "ABC-123", worklog: "10234", duration?: "1h", started?: "2026-11-06T09:00:00+01:00", comment?: "…"}
tickets {action: "worklog_delete", ticket: "ABC-123", worklog: "10234"}
```

- **`worklog_edit`** is `PUT /rest/api/3/issue/<KEY>/worklog/<id>` with what changes alone: at least
  one of `duration`, `started` and `comment` is required, and their forms are `log_time`'s
  (`comment` being the worklog's new text, Markdown converted to ADF, its mentions checked as every
  Jira text's are). What is left out stays as it is. **`worklog_delete`** is `DELETE
  /rest/api/3/issue/<KEY>/worklog/<id>`, with Jira's default `adjustEstimate=auto`. `ticket` and
  `worklog` are required, and `worklog` is the number `worklogs` gives.
- **Only the token's own account's worklogs**: the worklog is read first (`GET
  /rest/api/3/issue/<KEY>/worklog/<id>`) and its author compared with the account `worklogs`
  finds (`GET /rest/api/3/myself`, kept per project, entry and site, "Reading worklogs"). One of
  another author is refused before anything is asked (`refused: worklog 10234 is Jane Doe's, not
  your account's`), and so is one that is not on that work item or does not exist (`refused: ABC-1
  has no worklog 10234`). The worklog is read again, and the author checked again, when the call is
  done. Jira answers a worklog of another work item as well as one of the right work item, so the
  worklog's `issueId` is compared with the work item's id (`GET /rest/api/3/issue/<KEY>?fields=id`),
  never taken from a `404`.
- **Held for the user like `log_time`**: each edit and each delete is a write to Jira, judged like
  `comment`, answered at once, the result coming later as a delivery. The card says the work item,
  the worklog as it is and what it becomes, or that it is deleted: `It is now: 1h, started
  2026-11-06T08:00:00Z, "Pairing"`, `It becomes: 2h, started 2026-11-06T08:00:00Z, "Pairing"`, `It
  deletes the worklog 10234 of ABC-1: …`. The card is compared again when the user allows the call,
  as a reply's is: a worklog that was changed, deleted or given to another author in Jira
  between the card and the Allow is not written, and the user is told what it is now.
- **`worklog_delete` is the user's alone, in every mode, Full included**: a worklog deleted cannot
  be got back, so it is held as a base call, never passed by the judge, and Full does not let it
  through. `worklog_edit` stays as `log_time` is: judged in Auto, allowed in Full. The Auto judge
  reads the same lines as the card (`It is now`, `It becomes`), not the rules' reasons alone.
- **A comment cannot be cleared**: an empty `comment` is dropped as if it were left out, so
  `worklog_edit` cannot turn a worklog's comment into none; to remove the text, the user edits the
  worklog in Jira.
- **GitHub is refused** (`GitHub has no worklogs`); no entry named, or one with no username, is
  refused with `log_time`'s sentence. The secret is in no argument, result, event, log nor error:
  what Jira answers is masked of it.
- The tests send the calls to the fake Jira REST server of the `log_time` tests.

**The maintainer checks it on their Jira site**: one worklog of their own corrected and one
deleted on a real work item. The answers of the worklog endpoint to a `PUT` and a `DELETE` were not
read from a real site.

### A review reads Jira

A routine that lists the tickets waiting for the user's review reads, for a search, each ticket's
status and its comments with who wrote them and whom they mention, and the links between tickets
(#1126). All of it is a read: no call writes to a tracker.

- **A mention is a name.** A Jira comment's mention node (`{"type": "mention", "attrs": {"id": …,
  "text": "@Ada Lovelace"}}`) reads as `@Ada Lovelace` in `show`, in `comments` of `workspace.ticket`
  and in the search below; a node with no name reads `@someone`. The account id is the structured
  form, for a comparison: `show` adds under a comment `mentions @Ada Lovelace (account 5b10…),
  @Grace Hopper (account 712020:…)`, and the JSON of a comment has `account` (its author's) and
  `mentions` (`[{"account", "name"}]`). The comment of a Bitbucket Cloud pull request writes a
  mention `@{<account id>}`: it is read as the name (`GET /users/<id>`, once per account, at most 30
  accounts a pull request), `@someone` for an account Cloud does not give, never an id. GitHub's
  `@login` is a name already; Data Center's text is read as it is.
- **Markup the tracker adds is removed.** `<custom …>` and `</custom>` tags in a text (a comment's
  mention or a smart value, as some sites write them) are dropped, the words between them kept;
  nothing keeps the tags.
- **A search that brings what a review needs.** `tickets {"action": "search", "jql": "project =
  ABC AND statusCategory != Done AND comment ~ \"Ada\"", "detail": "full"}` runs the search with
  `--paginate`, so every page is read (up to 10000 tickets, said when reached), or `limit`
  tickets (`limit` also bounds a short search), then reads each ticket found with `acli jira
  workitem view` (`summary,status,comment,issuelinks,attachment`, six at a time): a search is not
  asked `comment` nor `issuelinks`, which `acli` refuses among a search's fields (above). Each
  ticket is its line, then `Status: In Review (category: indeterminate)`, its comments as `show`
  gives them (author, date, text, the `mentions` line; the newest 30, the older counted) and its
  links as `show` gives them (`blocks ABC-9 (To Do): …`, `is blocked by …`, with the other key). A
  ticket whose `view` fails says so under its line, the others are shown. **`detail full` and
  `limit` are a Jira search's**: a `list` and a GitHub search refuse them, naming the other way
  (`show` reads one ticket with its comments). A search is a read, held by no gate, and not kept
  across a write.
- **Who the user is.** `tickets {"action": "me"}` says which account is the user's, from the
  connection: on Jira `GET /rest/api/3/myself` with the project's tracker key (as `worklogs`
  reads it, asked once and kept; the secret is in no answer; no
  entry is refused with how to set one), on GitHub `gh api user`. A prompt can then say "my
  comments": those whose `author account` is that account, and whose mentions carry it. A read,
  never held.
- Not confirmed against a real site: the comments and links `view` prints for a ticket found by a
  search are the shapes `show` already reads; one search of a review is for the maintainer to
  check on their Jira site. A review is one `view` per ticket found: a search of hundreds of
  tickets is that many reads (six at a time), which `limit` bounds.
- The tests: `crates/flottille/tests/ticket_jira_review.rs` (the fake `acli`, a fake HTTP site for
  `myself`, the daemon's in-memory keyring) and `forge_threads.rs` (Bitbucket Cloud).

### Reading worklogs

`tickets worklogs {from, to?, ticket?, author?}` answers "what does Jira say about last Friday?":
the worklogs of a day (`from`) or of a range (`from` to `to`, both days as `YYYY-MM-DD`), with their
durations. It is a read, **never held** (like `show`), through Jira's REST API with the tracker key
of `log_time`: the daemon uses the secret itself, toward the site the tracker
names and no other, and the agent sees the entry's name only. The secret is in no result, event,
log nor error, and every ticket text in the answer is masked as `search` and `show` results are.
No entry named, one the project does not see, or one with no username is refused with the same
sentence as `log_time`, how to set one up. GitHub is refused: `GitHub has no worklogs`.

- **Whose time**: by default the token's own account, `GET /rest/api/3/myself` once, kept for the
  daemon's life per project, entry and site (an entry set again is asked again, so that a changed
  entry never has another's account). `author` is another account, by its id or by a name
  `people` finds. The answer says it: `your account (Jane Doe)`, so that the agent does not guess.
- **Which work items**: the JQL `project in (<the tracker's>) AND worklogDate >= from-1 AND
  worklogDate <= to+1 AND worklogAuthor = <account>`, bounded to 100 work items (`search/jql`), and
  said when the site had more (`the search was cut at 100 work items`); with `ticket`, that work
  item alone, with no search. Then each one's worklogs (`/rest/api/3/issue/<KEY>/worklog`, read
  page by page as the site pages them, `startAt` and `total`), **kept only those of the account
  and started inside the range in the user's time zone**: the machine's, as the quota reset times
  are read, said in the answer (`the days in the time zone Europe/Paris`). A worklog started at
  23:30 the day before in that zone is left out whatever offset Jira wrote it with. The JQL's dates
  are read by Jira in the time zone of the account's profile, which may not be the machine's, so
  the search is **widened by one day on each side** and the exact cut is Flottille's, in the
  machine's zone. The margin holds while the two zones are less than 24 hours apart. The worklog
  endpoint is asked for the range too (`startedAfter` and `startedBefore`, in milliseconds, with a
  day of margin each side), so that the worklogs of other days are not all read; the local cut
  stays.
- **The answer**: per day, each worklog as `KEY title — 1h30 (started 09:12, worklog 10234)
  "comment"` (the comment as one line, cut at 300 characters; the worklog's id is what
  `worklog_edit` and `worklog_delete` take), the day's total, then the range's total.
- **`search` and anyone's worklogs**: a `jql` that uses `worklogDate` without `worklogAuthor` (`=`
  or `in`; `!=` and `not in` do not keep to anyone) matches
  the work items on which *anyone* logged time that day, not the user's: its result says so.
- The tests send the calls to the fake Jira REST server of the `log_time` tests
  (`FLOTTILLE_TEST_JIRA_BASE`), with the daemon's in-memory keyring and `TZ=Europe/Paris`.

**The maintainer checks it on their Jira site**: their time of one day, compared with Jira's own
report; the answers of `myself`, of the search and of the worklog endpoint were not read from a real
site.

## Tests

Tests never call GitHub or Jira nor use anyone's sign-in: a fake `gh` (`crates/flottille-fake-gh`,
which answers `issue view`, `issue list`, the issue writes, the `gh project` calls of a status, the
missing `project` scope and the milestones of a repository, `crates/flottille/tests/ticket_milestones.rs`, too) and a fake `acli`
(`crates/flottille-fake-acli`, `workitem view`, `workitem search` and the writes; it reads the
files of `--description-file` and `--body-file` and ends with 1 on a document that is not valid
ADF, so that a test catches one; without a scripted `search`, a search finds the work items its
JQL's `project in`, `text ~`, `comment ~` and `updated >= "-<n>d"` find, as a site does, and the
fake `gh` reads `in:` and `updated:>=` of an issue search), first on the
`PATH` of the test's daemon, answer from a script and record every call; the repositories are
throwaway ones whose `origin` is set to a GitHub URL after their workspace is made, and whose
forge and tracker are declared with `project.set_settings`
(`crates/flottille/tests/tickets.rs`).
