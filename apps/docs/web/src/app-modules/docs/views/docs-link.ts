export function portalOrigin(
  location: Pick<Location, 'ancestorOrigins'> | null | undefined = typeof window ===
  'undefined'
    ? null
    : window.location,
): string {
  const origins = location?.ancestorOrigins;
  if (!origins || origins.length === 0) return '';
  const origin = origins[0];
  return /^https?:\/\/[^/]+$/.test(origin) ? origin : '';
}

export function portalUrlFor(
  basePath: string,
  appPath: string,
  origin: string = portalOrigin(),
): string {
  const path = appPath.startsWith('/') ? appPath : `/${appPath}`;
  return `${origin}${basePath.replace(/\/+$/, '')}${path}`;
}

export async function copyText(
  text: string,
  doc: Document = document,
  clipboard: Pick<Clipboard, 'writeText'> | undefined = typeof navigator ===
  'undefined'
    ? undefined
    : navigator.clipboard,
): Promise<boolean> {
  try {
    if (clipboard) {
      await clipboard.writeText(text);
      return true;
    }
  } catch {
    // Blocked by the frame's permissions policy; try the legacy command.
  }
  const field = doc.createElement('textarea');
  field.value = text;
  field.setAttribute('readonly', '');
  field.style.position = 'fixed';
  field.style.opacity = '0';
  doc.body.append(field);
  try {
    field.select();
    return typeof doc.execCommand === 'function' && doc.execCommand('copy');
  } catch {
    return false;
  } finally {
    field.remove();
  }
}
