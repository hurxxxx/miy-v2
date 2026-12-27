export type BrowserDownloadAnchor = {
  href: string;
  download: string;
  click: () => void;
  remove: () => void;
};

export type BrowserDownloadAdapter = {
  createObjectUrl: (blob: Blob) => string;
  revokeObjectUrl: (url: string) => void;
  createAnchor: () => BrowserDownloadAnchor;
  appendAnchor: (anchor: BrowserDownloadAnchor) => void;
  openUrl: (url: string) => void;
};

export const defaultBrowserDownloadAdapter: BrowserDownloadAdapter = {
  createObjectUrl: (blob) => URL.createObjectURL(blob),
  revokeObjectUrl: (url) => URL.revokeObjectURL(url),
  createAnchor: () => document.createElement('a'),
  appendAnchor: (anchor) => {
    document.body.appendChild(anchor as HTMLAnchorElement);
  },
  openUrl: (url) => {
    window.location.assign(url);
  },
};
