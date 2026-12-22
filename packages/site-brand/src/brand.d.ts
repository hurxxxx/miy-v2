export type SiteBrand = {
  name: string;
  shortName?: string;
  accent?: string;
  logo?: string;
  logoDark?: string;
  icon?: string;
  loginMessage?: string;
  loginMessageEn?: string;
};
export function loadBrand(signal: AbortSignal): Promise<SiteBrand | null>;
export function shortLabel(brand: SiteBrand): string;
export function loginMessage(brand: SiteBrand | null, lang: string): string;
export function palette(accent: string, dark: boolean): { accent: string; hover: string; ink: string };
export function applyDocumentBrand(brand: SiteBrand | null): () => void;
