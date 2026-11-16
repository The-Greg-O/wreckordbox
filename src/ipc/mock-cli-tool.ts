import type { CliTool } from "./types";

/**
 * Preferences › Command-line tool against nothing real: links "made" and
 * "removed" in memory. Offered only when asked for (`?cliTool`), as only
 * the macOS app offers it.
 */
export function mockCliTool(offered: boolean) {
  let tool: CliTool = {
    available: offered,
    installed: false,
    folder: "/Users/dj/.local/bin",
    link: "/Users/dj/.local/bin/wreckordbox",
    target: "/Applications/wreckordbox.app/Contents/MacOS/wreckordbox",
    pathLine: 'export PATH="$HOME/.local/bin:$PATH"',
    problem: null,
  };
  const answer = () => Promise.resolve({ ...tool });
  return {
    cliTool: answer,
    installCliTool: () => {
      if (!tool.available) return Promise.reject(new Error("The command-line tool is not part of this copy of wreckordbox."));
      tool = { ...tool, installed: true };
      return answer();
    },
    removeCliTool: () => {
      tool = { ...tool, installed: false };
      return answer();
    },
  };
}
