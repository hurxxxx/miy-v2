import { vi } from 'vitest';
import './platform/i18n';

Object.defineProperty(window, 'scrollTo', {
  configurable: true,
  value: vi.fn(),
});
