import { expect, test } from "testingterm";

export function echoes(word) {
  test(`echoes ${word}`, async ({ launch }) => {
    await expect(launch(`echo ${word}`)).toHaveText(word);
  });
}
