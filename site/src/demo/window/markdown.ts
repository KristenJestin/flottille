/**
 * The little Markdown the conversation's texts use, read into plain data the view draws: blocks
 * (a paragraph, a heading, an ordered or a bulleted list) and, inside them, runs of text, `code`
 * and **strong**. No HTML is made from the text: every run is drawn as text.
 */

export interface Run {
  readonly text: string;
  readonly code?: boolean;
  readonly strong?: boolean;
}

export type Block =
  | { readonly kind: 'paragraph'; readonly runs: readonly Run[] }
  | { readonly kind: 'heading'; readonly level: number; readonly runs: readonly Run[] }
  | {
      readonly kind: 'list';
      readonly ordered: boolean;
      readonly items: readonly (readonly Run[])[];
    };

/** The runs of one line: `code` first, then **strong** inside what is not code. */
export function runs(line: string): Run[] {
  const out: Run[] = [];
  line.split(/(`[^`]+`)/).forEach((part) => {
    if (!part) return;
    if (part.startsWith('`') && part.endsWith('`') && part.length > 1) {
      out.push({ text: part.slice(1, -1), code: true });
      return;
    }
    part.split(/(\*\*[^*]+\*\*)/).forEach((piece) => {
      if (!piece) return;
      if (piece.startsWith('**') && piece.endsWith('**') && piece.length > 3) {
        out.push({ text: piece.slice(2, -2), strong: true });
      } else {
        out.push({ text: piece });
      }
    });
  });
  return out;
}

/** The blocks of a text: a blank line ends a block, a list goes on while its items do. */
export function blocks(text: string): Block[] {
  const out: Block[] = [];
  let paragraph: string[] = [];
  let list: { ordered: boolean; items: Run[][] } | null = null;
  const flush = () => {
    if (paragraph.length) out.push({ kind: 'paragraph', runs: runs(paragraph.join(' ')) });
    if (list) out.push({ kind: 'list', ordered: list.ordered, items: list.items });
    paragraph = [];
    list = null;
  };
  for (const line of text.split('\n')) {
    const heading = /^(#{1,6})\s+(.*)$/.exec(line);
    const ordered = /^\d+\.\s+(.*)$/.exec(line);
    const bullet = /^[-*]\s+(.*)$/.exec(line);
    if (!line.trim()) {
      flush();
    } else if (heading) {
      flush();
      out.push({ kind: 'heading', level: heading[1]?.length ?? 1, runs: runs(heading[2] ?? '') });
    } else if (ordered || bullet) {
      const isOrdered = Boolean(ordered);
      const item = (ordered ?? bullet)?.[1] ?? '';
      if (paragraph.length || (list && list.ordered !== isOrdered)) flush();
      list ??= { ordered: isOrdered, items: [] };
      list.items.push(runs(item));
    } else {
      if (list) flush();
      paragraph.push(line.trim());
    }
  }
  flush();
  return out;
}
