export function safeFilename(title: string, extension: string): string {
  const base =
    title
      .trim()
      .replace(/[^a-zA-Z0-9가-힣._-]+/g, '-')
      .replace(/^-+|-+$/g, '') || 'whiteboard';
  return `${base}.${extension}`;
}
