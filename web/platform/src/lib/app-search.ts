// Search only the current user's visible catalog. Preserve the original input
// for the separate content search. NFKC also converts compatibility jamo to
// the leading consonants used by decomposed Korean syllables.
const compact = (value: string) => value.normalize("NFKC").toLowerCase().replace(/\s+/g, "");

export function appMatcher(query: string) {
  const needle = compact(query);
  const initials = /^[\u1100-\u1112]+$/.test(needle);
  return (text: string) => {
    const value = compact(text);
    if (value.includes(needle)) return true;
    return initials && value.replace(/[\uac00-\ud7a3]/g, syllable => syllable.normalize("NFD")[0]).includes(needle);
  };
}
