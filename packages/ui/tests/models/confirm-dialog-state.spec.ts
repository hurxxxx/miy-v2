import { expect, test } from "@playwright/test";

import {
  cancelCurrentDialog,
  confirmCurrentDialog,
} from "../../src/lib/feedback/confirm-dialog-state";

test.describe("confirm dialog state", () => {
  test("ignores confirm and cancel transitions when no request is open", () => {
    expect(confirmCurrentDialog(null)).toEqual({
      state: null,
      completion: null,
    });
    expect(cancelCurrentDialog(null)).toEqual({
      state: null,
      completion: null,
    });
  });
});
