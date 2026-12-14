/**
 * The rows of the rail's Agents (flottille-window session.rs, `rail_rows`): the agents in tree
 * order; a child that ended (and all of its own) is left out and counted in the "N ended" row that
 * closes its parent's children, unless that row is open. Shared by the rail and the film's checks.
 */
import type { Rail, RailAgent } from '../state';

export type RailRow =
  | { kind: 'agent'; agent: RailAgent; depth: number }
  | { kind: 'ended'; parent: string; count: number; depth: number; open: boolean };

export function railRows(rail: Rail): RailRow[] {
  const out: RailRow[] = [];
  const children = (id: string) => rail.agents.filter((a) => a.parent === id);
  const allEnded = (id: string): boolean => children(id).every((c) => c.ended && allEnded(c.id));
  const walk = (parent: RailAgent, depth: number) => {
    const gathered: RailAgent[] = [];
    for (const child of children(parent.id)) {
      if (child.ended && allEnded(child.id)) {
        gathered.push(child);
      } else {
        out.push({ kind: 'agent', agent: child, depth });
        walk(child, depth + 1);
      }
    }
    if (gathered.length === 0) return;
    const open = rail.openEnded.includes(parent.id);
    out.push({ kind: 'ended', parent: parent.id, count: gathered.length, depth, open });
    if (open) for (const agent of gathered) out.push({ kind: 'agent', agent, depth });
  };
  for (const top of rail.agents.filter((a) => a.parent === null)) {
    out.push({ kind: 'agent', agent: top, depth: 0 });
    walk(top, 1);
  }
  return out;
}
