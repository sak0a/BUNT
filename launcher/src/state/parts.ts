// The parts of a page that has them: Graphics.
import { visible, type World } from "./rules.ts";
import type { Page } from "./schema.ts";

/** The parts of a page, in its order. */
export const partsOf = (page: Page): string[] => [...new Set(page.sections.flatMap(({ part }) => part ?? []))];

/** What the help shows for a part: its first row that is there. */
export const firstRow = (page: Page, part: string, world: World): string | undefined =>
  page.sections.filter((own) => own.part === part).flatMap(({ rows }) => rows).find((row) => visible(row, world))?.key;

/** The part that has a row. */
export const partOf = (page: Page, key: string): string | undefined => page.sections.find(({ rows }) => rows.some((row) => row.key === key))?.part;
