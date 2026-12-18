import { expect, test } from "vitest";

import { FILLED_IN_PHASE } from "./index.ts";

test("the placeholder names the phase that fills the package", () => {
  expect(FILLED_IN_PHASE).toBe(16);
});
