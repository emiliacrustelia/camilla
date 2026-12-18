// ESLint flat config for the whole ui/ workspace (phase 15 task 1). Each
// package runs `eslint .`, which finds this file; the root package lints
// this file and tests/.
//
// - @eslint/js recommended, plus typescript-eslint strictTypeChecked with
//   type information from each package's tsconfig.json (project service).
// - 04 M4: no `postMessage(…, "*")`. The host and the preview frames talk
//   over a MessageChannel set up by a nonce handshake, never by posting to
//   any origin. xtask's `m4_no_post_message_star` test greps ui/ for the
//   same calls, including in files ESLint doesn't read (.html, .vue).

import js from "@eslint/js";
import { defineConfig } from "eslint/config";
import tseslint from "typescript-eslint";

const M4_MESSAGE =
  'postMessage to "*" sends to any origin (04 M4). Use the MessageChannel port, or name the exact target origin.';

/** The call's second argument is the string `*`, in any quotes. */
const STAR_ARGUMENT = [
  "[arguments.1.type='Literal'][arguments.1.value='*']",
  "[arguments.1.type='TemplateLiteral'][arguments.1.expressions.length=0][arguments.1.quasis.0.value.cooked='*']",
];

/** `x.postMessage(…)`, `x["postMessage"](…)` and a bare `postMessage(…)`. */
const POST_MESSAGE_CALLEE = [
  "[callee.property.name='postMessage']",
  "[callee.property.value='postMessage']",
  "[callee.name='postMessage']",
];

/** 04 M4: the `no-restricted-syntax` entries that forbid posting to "*". */
export const m4PostMessageStar = [
  ...POST_MESSAGE_CALLEE.flatMap((callee) =>
    STAR_ARGUMENT.map((star) => ({
      selector: `CallExpression${callee}${star}`,
      message: M4_MESSAGE,
    })),
  ),
  // The options form: `postMessage(data, { targetOrigin: "*" })`.
  ...POST_MESSAGE_CALLEE.map((callee) => ({
    selector: `CallExpression${callee} > ObjectExpression > Property[key.name='targetOrigin'][value.value='*']`,
    message: M4_MESSAGE,
  })),
];

export default defineConfig(
  {
    // Build outputs never sit in ui/ (they go to the target folder), but a
    // stray one must not be linted. The M21 fixtures are package.json only.
    ignores: ["**/dist/", "**/coverage/", "**/test-results/", "**/playwright-report/", "tests/m21-*/"],
  },
  js.configs.recommended,
  tseslint.configs.strictTypeChecked,
  {
    languageOptions: {
      parserOptions: {
        projectService: true,
        tsconfigRootDir: decodeURIComponent(new URL(".", import.meta.url).pathname),
      },
    },
  },
  {
    rules: {
      "no-restricted-syntax": ["error", ...m4PostMessageStar],
    },
  },
);
