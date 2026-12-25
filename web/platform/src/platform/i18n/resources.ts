import koBusiness from "./locales/ko-KR/business.json";
import enBusiness from "./locales/en-US/business.json";
import koCommon from "./locales/ko-KR/common.json";
import koAuth from "./locales/ko-KR/auth.json";
import koShell from "./locales/ko-KR/shell.json";
import koPortal from "./locales/ko-KR/portal.json";
import koConsole from "./locales/ko-KR/console.json";
import koDeployments from "./locales/ko-KR/deployments.json";
import koLauncher from "./locales/ko-KR/launcher.json";
import enCommon from "./locales/en-US/common.json";
import enAuth from "./locales/en-US/auth.json";
import enShell from "./locales/en-US/shell.json";
import enPortal from "./locales/en-US/portal.json";
import enConsole from "./locales/en-US/console.json";
import enDeployments from "./locales/en-US/deployments.json";
import enLauncher from "./locales/en-US/launcher.json";

export const resources = {
  "ko-KR": { common: koCommon, auth: koAuth, shell: koShell, portal: koPortal, console: koConsole, deployments: koDeployments, business: koBusiness, launcher: koLauncher },
  "en-US": { common: enCommon, auth: enAuth, shell: enShell, portal: enPortal, console: enConsole, deployments: enDeployments, business: enBusiness, launcher: enLauncher },
} as const;
