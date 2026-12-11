import { expect, test } from "testingterm";

import { echoes } from "./declares.mjs";

test("declared here", async ({ launch }) => {
  await expect(launch("echo here")).toHaveText("here");
});
echoes("one");
echoes("two");
