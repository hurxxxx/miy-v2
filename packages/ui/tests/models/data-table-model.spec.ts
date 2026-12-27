import { expect, test } from "@playwright/test";

import {
  isDataTableRowSelected,
  shouldActivateDataTableRowKey,
} from "../../src/lib/data-display/data-table-model";

test.describe("data table model", () => {
  test("resolves selected rows with the configured row id accessor", () => {
    const row = { id: "row-1", label: "First" };

    expect(
      isDataTableRowSelected(row, {
        selectedRowId: "row-1",
        getRowId: (item) => item.id,
      }),
    ).toBe(true);
    expect(
      isDataTableRowSelected(row, {
        selectedRowId: "row-2",
        getRowId: (item) => item.id,
      }),
    ).toBe(false);
    expect(isDataTableRowSelected(row, { selectedRowId: "row-1" })).toBe(false);
  });

  test("activates row keyboard actions only for enter and space", () => {
    expect(shouldActivateDataTableRowKey("Enter")).toBe(true);
    expect(shouldActivateDataTableRowKey(" ")).toBe(true);
    expect(shouldActivateDataTableRowKey("Escape")).toBe(false);
  });
});
