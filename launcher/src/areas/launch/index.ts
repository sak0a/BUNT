import { t } from "../../state/i18n.ts";
import type { Area } from "../area.ts";
import { copyTestInfo } from "../quality/match.ts";

export const area: Area = {
  tools: {
    "Copy Test Info": { run: copyTestInfo },
    "Copy Launch Info": {
      run: async (app) => {
        const text = await app.run<string>("launch.info");
        if (text === undefined) return;
        try {
          await navigator.clipboard.writeText(text);
          app.toast(t("msg.launchInfoCopied"), "E8C8");
        } catch (error) {
          app.toast(t("launch.copyFailed", error instanceof Error ? error.message : String(error)), "E7BA");
        }
      },
    },
  },
};
