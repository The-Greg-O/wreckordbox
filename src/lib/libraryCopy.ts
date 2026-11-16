/**
 * Switching between the rekordbox Library and the copy of it (wbx-689), as
 * Preferences and the command palette both offer it: asked first, since the
 * app starts again on the other Library.
 */
import type { Backend } from "@/ipc/types";

type Translate = (text: string, values?: Record<string, string | number>) => string;

/** The question asked before each switch, in the DJ's words. */
export function switchQuestion(toCopy: boolean, t: Translate): string {
  return toCopy
    ? [
      t("Switch to the copy of your Library?"),
      t("wreckordbox starts again on the copy. Your real Library is not changed."),
    ].join("\n")
    : [
      t("Switch to your real Library?"),
      t("wreckordbox starts again on it, with Library Protection on. The copy is kept, and you can switch back."),
    ].join("\n");
}

/** The question asked before "Make this copy my Library". */
export function makeMineQuestion(t: Translate): string {
  return [
    t("Make this copy your Library?"),
    t("From now on it is a real Library: Library Protection turns on, and writing key tags into your audio files is allowed again."),
    t("It stays in wreckordbox's folder, and rekordbox does not see it."),
    t("You can only go back by switching Libraries."),
  ].join("\n");
}

/**
 * Asks, then switches; the app starts again on the chosen Library. False
 * when the DJ said no; rejects with the reason when it could not switch.
 */
export async function switchLibraryCopy(backend: Backend, toCopy: boolean, t: Translate): Promise<boolean> {
  const sure = await backend.confirm(switchQuestion(toCopy, t), { yes: t("Switch"), no: t("Cancel") });
  if (!sure) return false;
  await backend.switchLibraryCopy(toCopy);
  return true;
}

/** "1.2 GB", for the welcome's size of the Library. */
export function copySize(bytes: number | null): string | null {
  if (bytes === null || !Number.isFinite(bytes) || bytes < 0) return null;
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return unit === 0 ? `${value} bytes` : `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`;
}

/**
 * The welcome's "Open an assistant" (wbx-689): the Assistant launcher's own
 * command when this build has one (`openAssistant`, from the launcher's
 * branch), else Preferences at its pane, `assistant`.
 */
export async function openAssistant(backend: Backend): Promise<void> {
  const launcher = (backend as Partial<{ openAssistant: () => Promise<unknown> }>).openAssistant;
  if (typeof launcher === "function") {
    await launcher.call(backend);
    return;
  }
  await backend.openPreferences("assistant");
}
