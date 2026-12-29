import { useTranslation } from "@/i18n";
import { runCommand } from "@/lib/commands";
import { AGENTS } from "@/lib/assistant";
import { usePreferencesContext } from "@/store/usePreferences";
import palette from "@/views/palette/CommandPalette.module.css";
import styles from "./AskClaudeButton.module.css";

/** The top bar's way to an assistant: "Ask Claude", or the other assistant the DJ chose in Preferences. */
export function AskClaudeButton() {
  const t = useTranslation();
  const { agent } = usePreferencesContext().preferences.assistant;
  const claude = agent === "claude" || agent === "claudeDesktop";
  const label = claude ? t("Ask Claude") : agent === "custom" ? t("Open assistant") : t("Open {agent}", { agent: AGENTS[agent].label });
  return (
    <button type="button" className={`${palette.opener} ${styles.button}`} data-testid="ask-claude"
      title={t("Open an assistant that works on this Library")}
      onClick={() => { runCommand(claude ? "askClaude" : "assistantLaunch"); }}>
      {label}
    </button>
  );
}
