import { describe, expect, it } from "vitest";

import { createMockAssistant } from "@/ipc/assistant";
import { openAgent } from "./assistant";
import { DEFAULT_PREFERENCES } from "./preferences";

const chosen = { ...DEFAULT_PREFERENCES.assistant, agent: "claudeDesktop" as const };

describe("openAgent", () => {
  it("writes a new folder's files, then opens Claude on it with the prompt", async () => {
    const assistant = createMockAssistant();
    expect(await openAgent(assistant, chosen, "Hi & hello")).toBeNull();
    expect(assistant.launched[0]?.argv[1]).toBe("claude://code/new?folder=%2FUsers%2Fdj%2Fwreckordbox-assistant&q=Hi%20%26%20hello");
    expect((await assistant.plan("claude", "")).every((file) => file.action === "unchanged")).toBe(true);
  });

  it("writes nothing when Claude is not installed", async () => {
    const assistant = createMockAssistant({ agentFound: false });
    expect((await openAgent(assistant, chosen, "Hi"))?.text).toBe("Claude desktop app was not found.");
    expect((await assistant.plan("claude", "")).every((file) => file.action === "create")).toBe(true);
  });

  it("leaves a folder with other settings alone and asks for a review", async () => {
    const assistant = createMockAssistant();
    const plan = assistant.plan.bind(assistant);
    assistant.plan = async (agent, folder) => (await plan(agent, folder)).map((file) => file.name === ".mcp.json" ? { ...file, action: "merge" as const, before: "{}" } : file);
    let wrote = false;
    assistant.setUp = () => { wrote = true; return Promise.resolve([]); };
    expect((await openAgent(assistant, chosen, "Hi"))?.review).toBe(true);
    expect(wrote).toBe(false);
    expect(assistant.launched).toEqual([]);
  });
});
