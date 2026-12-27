import { describe, expect, it, vi } from 'vitest';

import {
  getKoreanHolidayNames,
  getKoreanHolidayYearRange,
} from './korean-holidays';

describe('korean holidays', () => {
  it('includes the 2027 holiday dataset', () => {
    expect(getKoreanHolidayNames(2027, 0, 1)).toEqual(['1월 1일']);
    expect(getKoreanHolidayNames(2027, 1, 9)).toEqual([
      '대체공휴일(설날)',
    ]);
  });

  it('does not warn for supported 2027 lookups', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);

    getKoreanHolidayNames(2027, 4, 5);

    expect(warn).not.toHaveBeenCalled();
    warn.mockRestore();
  });
});

describe('korean holiday years', () => {
  it('reports the years the bundled dataset covers', () => {
    expect(getKoreanHolidayYearRange()).toEqual({ min: 2018, max: 2027 });
  });

  it('has holidays for every year in the range', () => {
    const { min, max } = getKoreanHolidayYearRange();

    for (let year = min; year <= max; year += 1) {
      expect(getKoreanHolidayNames(year, 9, 9), String(year)).toEqual([
        '한글날',
      ]);
    }
  });

  it('keeps every name when one date carries more than one', () => {
    expect(getKoreanHolidayNames(2025, 4, 5)).toEqual([
      '어린이날',
      '부처님 오신 날',
    ]);
  });

  it('answers null for an ordinary day', () => {
    expect(getKoreanHolidayNames(2026, 9, 6)).toBeNull();
  });
});
