// Keep the browser, harness and evidence directory on the same loopback profile.
const selected = process.env.MIY_SERVER_UI_PORT ?? "18157";
export const uiPort = Number(selected);
if (!/^\d+$/.test(selected) || uiPort < 1024 || uiPort + 8 > 65535) {
  throw new Error("MIY_SERVER_UI_PORT must be a loopback test port between 1024 and 65527");
}
export const origin = `http://127.0.0.1:${uiPort}`;
export const evidenceName = uiPort === 18157 ? "server-ui" : `server-ui-${uiPort}`;
