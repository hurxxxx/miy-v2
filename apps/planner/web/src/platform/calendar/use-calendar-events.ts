// Mock-mode: when the backend /api/v1/calendar/events endpoint does not yet exist
// (Phase 1.3), the hook can fall back to MOCK fixture instead of issuing a real
// request. This mode is opt-in via the `useMockData` option so production code can
// flip to real-mode just by removing the flag.
import { useCallback, useEffect, useMemo, useReducer } from 'react';

import { useAppApi } from '../runtime/runtime-context';
import { i18n } from '../i18n';

import { buildMockCalendarEvents, listCalendarEvents } from './calendar-api';
import {
  ALL_CALENDAR_SOURCES,
  type CalendarEvent,
  type CalendarSourceFilter,
} from './calendar-types';
import {
  calendarEventsReducer,
  getCalendarEventSourcesKey,
  INITIAL_CALENDAR_EVENTS_STATE,
} from './calendar-events-session';

export interface UseCalendarEventsOptions {
  from: string; // ISO date or datetime
  to: string; // exclusive
  sources?: CalendarSourceFilter;
  // Phase 1.3 escape hatch — defaults to true until Phase 2 backend is ready.
  useMockData?: boolean;
}

export interface UseCalendarEventsResult {
  events: CalendarEvent[];
  loading: boolean;
  error: string | null;
  refresh: () => void;
}

export function useCalendarEvents(
  options: UseCalendarEventsOptions,
): UseCalendarEventsResult {
  // miy: the app's own API client replaces the original auth token.
  const api = useAppApi();
  const { from, to, sources, useMockData = true } = options;
  const [{ error, events, loading, refreshToken }, dispatch] = useReducer(
    calendarEventsReducer,
    INITIAL_CALENDAR_EVENTS_STATE,
  );

  // Stable join string so changing source order doesn't refetch.
  const sourcesKey = useMemo(
    () => getCalendarEventSourcesKey(sources),
    [sources],
  );

  useEffect(() => {
    let cancelled = false;

    if (useMockData) {
      // Synchronous mock — no loading flicker.
      dispatch({
        type: 'loaded',
        events: buildMockCalendarEvents(),
      });
      return () => {
        cancelled = true;
      };
    }

    if (!api) {
      dispatch({ type: 'idle' });
      return () => {
        cancelled = true;
      };
    }

    dispatch({ type: 'loading' });
    listCalendarEvents(api, {
      from,
      to,
      sources: sources ?? ALL_CALENDAR_SOURCES,
    })
      .then((response) => {
        if (cancelled) return;
        // Imported external events may be untitled; label them per locale.
        const untitled = i18n.t('apps:planner.untitled');
        dispatch({
          type: 'loaded',
          events: response.items.map((event) =>
            event.title.trim() ? event : { ...event, title: untitled },
          ),
        });
      })
      .catch((err: Error) => {
        if (cancelled) return;
        dispatch({
          type: 'failed',
          message: err.message ?? i18n.t('apps:planner.loadFailed'),
        });
      });

    return () => {
      cancelled = true;
    };
  }, [refreshToken, api, from, to, sourcesKey, useMockData, sources]);

  const refresh = useCallback(() => {
    dispatch({ type: 'refresh' });
  }, []);

  return {
    events,
    loading,
    error,
    refresh,
  };
}
