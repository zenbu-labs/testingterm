import type { Reply } from "./engine.ts";
import type { TextQuery } from "./locator.ts";
import type { Box } from "./types.ts";

interface Row {
  row: number;
  text: string;
  // Each cell's length in UTF-16 units, column and width. Left out when every cell is one unit and one column.
  cells?: Array<[units: number, col: number, width: number]>;
}

// The engine finds plain text itself. For a regex it sends the rows, and `boxes` matches them here, where regexes are JavaScript's.
export function findParams(query: TextQuery, exact = false): Record<string, unknown> {
  return query instanceof RegExp ? { rows: true } : { text: query, exact };
}

export function boxes(reply: Reply, query: TextQuery): Box[] {
  if (!(query instanceof RegExp)) return reply.matches as Box[];
  const regex = new RegExp(query.source, query.global ? query.flags : `${query.flags}g`);
  const { width, height } = reply.cell as { width: number; height: number };
  const { left, top } = reply as unknown as { left: number; top: number };
  return (reply.rows as Row[]).flatMap(({ row, text, cells }) => {
    const units = cells?.flatMap(([length, col, wide]) => Array.from({ length }, () => ({ col, end: col + wide })));
    return [...text.matchAll(regex)].filter((match) => match[0]).map((match) => {
      const last = match.index + match[0].length - 1;
      const col = units ? units[match.index]!.col : match.index;
      const span = (units ? units[last]!.end : last + 1) - col;
      const [x, y, w] = [left + col * width, top + row * height, span * width];
      return { text: match[0], row, col, width: span, x, y, w, h: height, center: { x: x + w / 2, y: y + height / 2 } };
    });
  });
}
