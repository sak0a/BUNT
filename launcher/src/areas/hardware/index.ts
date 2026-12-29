import type { Area } from "../area.ts";
import { noExcuseSetup } from "./noexcuse.ts";

// The card is the Play page's to place: hardwareCard in card.ts. The rows are in rules.ts.
export const area: Area = {
  under: { NoExcuseMode: noExcuseSetup },
};
