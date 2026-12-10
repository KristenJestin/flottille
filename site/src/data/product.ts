/** Names the page lists as they are, in every language. */

/**
 * The tools of a lead, by family rather than one by one (`docs/tools.md` lists them all):
 * `agent_*`, `session_*` and `fs_*` stand for their family.
 */
export const leadTools = [
  { group: 'agents', tools: ['agent_*', 'approval_answer'] },
  { group: 'sessions', tools: ['ask', 'session_*', 'report', 'wake'] },
  { group: 'files', tools: ['fs_*', 'search'] },
  { group: 'runs', tools: ['run', 'tasks', 'services'] },
  { group: 'project', tools: ['workspace', 'project', 'skills', 'setup'] },
  { group: 'outside', tools: ['web', 'forge', 'tickets', 'vault'] },
  { group: 'specs on', tools: ['spec'] },
] as const;

export const providers = ['Claude Code', 'Codex', 'OpenCode'] as const;
export const forges = ['GitHub', 'Bitbucket', 'Jira'] as const;
