import { expect, test } from "@playwright/test";

import {
  cancelCurrentPromptDialog,
  openPromptDialog,
  submitCurrentPromptDialog,
  type PromptDialogRequest,
} from "../../src/lib/feedback/prompt-dialog-state";

function request(
  overrides: Partial<PromptDialogRequest> = {},
): PromptDialogRequest {
  return {
    title: "Rename item",
    description: "Choose a visible name.",
    placeholder: "Item name",
    defaultValue: "Current name",
    submitLabel: "Save",
    cancelLabel: "Cancel",
    resolve: () => {},
    ...overrides,
  };
}

test.describe("prompt dialog state", () => {
  test("replaces an open prompt request and completes the current request as cancelled", () => {
    const currentRequest = request({ title: "First" });
    const nextRequest = request({ title: "Second" });

    const transition = openPromptDialog(currentRequest, nextRequest);

    expect(transition.state).toBe(nextRequest);
    expect(transition.completion).toEqual({
      resolve: currentRequest.resolve,
      value: null,
    });
  });

  test("ignores submit and cancel transitions when no request is open", () => {
    expect(submitCurrentPromptDialog(null, "New name")).toEqual({
      state: null,
      completion: null,
    });
    expect(cancelCurrentPromptDialog(null)).toEqual({
      state: null,
      completion: null,
    });
  });
});
