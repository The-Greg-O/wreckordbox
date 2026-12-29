/**
 * Advanced › Others › Command-line tool (macOS): the `wreckordbox` CLI and
 * the `wreckordbox-mcp` MCP server ship inside the app; this puts links to
 * them in ~/.local/bin, or takes them away. Shown only where the backend
 * offers it (the macOS app, with both programs inside).
 */
import { useEffect, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { CliTool } from "@/ipc/types";
import { errorMessage } from "@/lib/errorMessage";
import styles from "./Preferences.module.css";
import { Button, Note, Section } from "./controls";

export function CommandLineToolSection() {
  const [tool, setTool] = useState<CliTool | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        const found = await (await getBackend()).cliTool();
        if (live) setTool(found);
      } catch {
        if (live) setTool(null);
      }
    })();
    return () => { live = false; };
  }, []);

  if (!tool?.available) return null;

  const run = async (action: "install" | "remove") => {
    setBusy(true);
    setFailed(null);
    try {
      const backend = await getBackend();
      setTool(await (action === "install" ? backend.installCliTool() : backend.removeCliTool()));
    } catch (error) {
      setFailed(errorMessage(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Section title="Command-line tool" id="command-line-tool">
      <Note>
        The wreckordbox command and the wreckordbox-mcp server for assistants are inside this app.
        Installing adds links to them in {tool.folder}, and changes nothing else.
      </Note>
      <dl className={styles.facts}>
        <dt>Command</dt>
        <dd>{tool.link}</dd>
        <dt>Links to</dt>
        <dd>{tool.target}</dd>
        <dt>Status</dt>
        <dd>{tool.installed ? "Installed" : "Not installed"}</dd>
      </dl>
      {tool.installed ? (
        <Button onClick={() => { void run("remove"); }} disabled={busy}>Remove the command-line tool</Button>
      ) : (
        <Button onClick={() => { void run("install"); }} disabled={busy || tool.problem !== null}>
          Install the command-line tool
        </Button>
      )}
      {tool.problem ? <Note failed>{tool.problem}</Note> : null}
      {failed ? <Note failed>{failed}</Note> : null}
      {tool.installed && tool.pathLine ? (
        <>
          <Note>
            Terminal finds programs on your PATH, and {tool.folder} does not look like it is on it. Add this
            line to ~/.zprofile, then open a new Terminal window:
          </Note>
          <Note><code>{tool.pathLine}</code></Note>
        </>
      ) : null}
    </Section>
  );
}
