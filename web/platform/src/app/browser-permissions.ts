// This label catalog also limits what the portal can put in an iframe policy.
// The cross-origin browser test checks it against Core's frame-features.txt.
export const browserPermissionLabels: Readonly<Record<string, string>> = {
  "frame:microphone": "microphone",
  "frame:camera": "camera",
  "frame:display-capture": "displayCapture",
  "frame:geolocation": "geolocation",
  "frame:clipboard-read": "clipboardRead",
  "frame:clipboard-write": "clipboardWrite",
  "frame:fullscreen": "fullscreen",
  "frame:speaker-selection": "speakerSelection",
  "frame:autoplay": "autoplay",
  "frame:picture-in-picture": "pictureInPicture",
  "frame:screen-wake-lock": "screenWakeLock",
  "frame:on-device-speech-recognition": "onDeviceSpeechRecognition",
  "frame:local-fonts": "localFonts",
  "frame:window-management": "windowManagement",
  "frame:usb": "usb",
  "frame:serial": "serial",
  "frame:hid": "hid",
  "frame:midi": "midi",
  "frame:gamepad": "gamepad",
  "frame:accelerometer": "accelerometer",
  "frame:gyroscope": "gyroscope",
  "frame:magnetometer": "magnetometer",
};

export function isBrowserPermission(permission: string): boolean {
  return Object.hasOwn(browserPermissionLabels, permission);
}

export function validAutomaticPermissions(value: unknown, requested: string[]): value is string[] | undefined {
  return value === undefined || (Array.isArray(value) && new Set(value).size === value.length &&
    value.every(name => typeof name === "string" && isBrowserPermission(name) && requested.includes(name)));
}

export function availablePermissions(approval: { approvedPermissions: string[]; automaticPermissions?: string[] }) {
  return [...new Set([...approval.approvedPermissions, ...(approval.automaticPermissions ?? [])])];
}
