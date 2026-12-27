import { expect, test, type Page } from "@playwright/test";
import { join } from "node:path";

type Model = typeof import("../../src/lib/overlay/dialog-surface-model");
declare global {
  interface Window {
    dialogSurfaceModel: Model;
  }
}
async function loadModel(page: Page) {
  const source = join(
    test.info().config.rootDir,
    "../src/lib/overlay/dialog-surface-model.ts",
  );
  await page.goto("/primitives.html");
  await page.addScriptTag({
    type: "module",
    content: `import * as model from ${JSON.stringify(`/@fs${source}`)}; window.dialogSurfaceModel = model;`,
  });
  await page.waitForFunction(() => Boolean(window.dialogSurfaceModel));
}

test.describe("dialog surface model", () => {
  test("keeps floating layers from dismissing dialogs", async ({ page }) => {
    await loadModel(page);
    const result = await page.evaluate(() => {
      const { isFloatingLayerOutsideEvent, shouldPreventOutsideInteraction } =
        window.dialogSurfaceModel;
      const layer = document.createElement("div");
      const target = document.createElement("button");
      layer.setAttribute("data-ui-floating-layer", "");
      layer.append(target);
      document.body.append(layer);

      const event = new MouseEvent("mousedown", { bubbles: true });
      target.dispatchEvent(event);

      const outside = new MouseEvent("mousedown", { bubbles: true });
      document.body.dispatchEvent(outside);

      const observed = {
        layer: [
          isFloatingLayerOutsideEvent(event),
          shouldPreventOutsideInteraction(event, true),
        ],
        page: [
          isFloatingLayerOutsideEvent(outside),
          shouldPreventOutsideInteraction(outside, true),
          shouldPreventOutsideInteraction(outside, false),
        ],
      };

      layer.remove();
      return observed;
    });

    expect(result).toEqual({ layer: [true, true], page: [false, false, true] });
  });

  test("recognizes floating layer targets from Radix outside event details", async ({
    page,
  }) => {
    await loadModel(page);
    const result = await page.evaluate(() => {
      const { isFloatingLayerOutsideEvent, shouldPreventOutsideInteraction } =
        window.dialogSurfaceModel;
      const layer = document.createElement("div");
      const target = document.createElement("button");
      layer.setAttribute("data-ui-floating-layer", "");
      layer.append(target);
      document.body.append(layer);

      const originalEvent = new MouseEvent("pointerdown", { bubbles: true });
      target.dispatchEvent(originalEvent);

      const outsideEvent = new CustomEvent(
        "dismissableLayer.pointerDownOutside",
        {
          bubbles: false,
          cancelable: true,
          detail: { originalEvent },
        },
      );
      document.body.dispatchEvent(outsideEvent);

      const observed = [
        isFloatingLayerOutsideEvent(outsideEvent),
        shouldPreventOutsideInteraction(outsideEvent, true),
      ];

      layer.remove();
      return observed;
    });

    expect(result).toEqual([true, true]);
  });
});
