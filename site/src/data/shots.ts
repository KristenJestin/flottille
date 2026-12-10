/**
 * The screenshots of Flottille's window in `public/shots/`, with their pixel size: a
 * picture is never shown larger than its own pixels, so its text stays sharp.
 */

export interface Picture {
  src: string;
  width: number;
  height: number;
}

const full = (name: string): Picture => ({ src: `/shots/${name}.webp`, width: 1440, height: 900 });

/** The whole window, one per chapter of the demo, in the order they are shown. */
export const demoShots = [
  { key: 'session', ...full('session-lead') },
  { key: 'child', ...full('child-read-only') },
  { key: 'waiting', ...full('request-details') },
  { key: 'project', ...full('project-page') },
  { key: 'run', ...full('run-output') },
] as const;

export type DemoChapter = (typeof demoShots)[number]['key'];

/** The pictures of the feature sections: crops of the same captures. */
export const sectionShots = {
  subagents: { src: '/shots/crop-subagents.webp', width: 750, height: 440 },
  waiting: { src: '/shots/crop-waiting.webp', width: 290, height: 860 },
  project: { src: '/shots/crop-project.webp', width: 900, height: 745 },
  run: full('run-output'),
} satisfies Record<string, Picture>;
