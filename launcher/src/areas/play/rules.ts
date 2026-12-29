import type { Rules } from "../../state/rules.ts";
import { shown } from "../../state/values.ts";

// Get-BaseVal needs nothing here: "Profile" where a row has it, else the launcher's default, is what `row.base` of
// schema/settings.json is already (tests/play.test.mjs).
export const rules: Rules = {
  visible: (row, { values, facts: { playProfile } }) => row.key !== "LegacyGpu" || (playProfile?.legacy ?? shown(row, values) !== "Auto"),
};
