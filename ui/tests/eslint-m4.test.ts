// 04 M4: the workspace's own ESLint config refuses `postMessage(…, "*")`
// (phase 15 task 1). The snippets run through ui/eslint.config.js itself,
// with type information turned off so they need no tsconfig project.
//
// xtask's `m4_no_post_message_star` grep test knows this file: the
// snippets below are its proof that the grep finds these calls, and it
// fails on such a call anywhere else in ui/.

import { ESLint } from "eslint";
import tseslint from "typescript-eslint";
import { describe, expect, test } from "vitest";

const ui = decodeURIComponent(new URL("..", import.meta.url).pathname);

const TS_PRELUDE = "declare const target: Window; declare const data: unknown;\n";

/** The `no-restricted-syntax` messages ESLint gives `code` in a host file. */
async function m4Messages(code: string, file = "host/src/m4-fixture.ts"): Promise<string[]> {
  const eslint = new ESLint({
    cwd: ui,
    overrideConfigFile: `${ui}eslint.config.js`,
    overrideConfig: tseslint.configs.disableTypeChecked,
  });
  const text = file.endsWith(".ts") ? TS_PRELUDE + code : code;
  const results = await eslint.lintText(text, { filePath: `${ui}${file}` });
  const messages = results.flatMap((result) => result.messages);
  const fatal = messages.filter((message) => message.fatal === true);
  expect(fatal, "the snippet must parse").toEqual([]);
  return messages
    .filter((message) => message.ruleId === "no-restricted-syntax")
    .map((message) => message.message);
}

describe("m4_post_message_star", () => {
  test.each([
    'target.postMessage(data, "*");',
    "target.postMessage(data, '*');",
    "target.postMessage(data, `*`);",
    "target.postMessage?.(data, '*');",
    'window.parent.postMessage(data, "*", []);',
    'target["postMessage"](data, "*");',
    'postMessage(data, "*");',
    'target.postMessage(data, { targetOrigin: "*" });',
  ])("refuses %s", async (code) => {
    const messages = await m4Messages(code);
    expect(messages).toHaveLength(1);
    expect(messages[0]).toContain("04 M4");
  });

  test.each([
    "target.postMessage(data, origin);",
    'target.postMessage(data, "https://example.org");',
    "target.postMessage(data, `${location.origin}`);",
    'target.postMessage(data, { targetOrigin: "https://example.org" });',
    "new MessageChannel().port1.postMessage(data);",
    "new MessageChannel().port1.postMessage(data, []);",
    'target.notPostMessage(data, "*");',
  ])("allows %s", async (code) => {
    expect(await m4Messages(code)).toEqual([]);
  });

  test("also applies to JavaScript files", async () => {
    const messages = await m4Messages('window.parent.postMessage({}, "*");', "page-runtime/src/m4-fixture.js");
    expect(messages).toHaveLength(1);
  });
});
