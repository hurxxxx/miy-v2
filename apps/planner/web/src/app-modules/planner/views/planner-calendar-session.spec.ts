import { describe, expect, it } from 'vitest';

import {
  closePlannerEventModal,
  initializePlannerCalendarSession,
  openPlannerEventCreate,
  openPicker,
  pickDate,
} from './planner-calendar-session';

describe('planner calendar session', () => {
  it('syncs the picker cursor to the current calendar date when opened', () => {
    const session = initializePlannerCalendarSession({
      today: new Date(2026, 0, 3),
      viewMode: 'Month',
      surfaceMode: 'calendar',
      timelineRangeDays: 28,
    });

    const nextSession = openPicker({
      ...session,
      calendarState: {
        currentDate: new Date(2026, 9, 14),
        rangeStart: '2026-09-27',
        rangeEnd: '2026-11-08',
      },
    });

    expect(nextSession.pickerOpen).toBe(true);
    expect(nextSession.pickerYear).toBe(2026);
    expect(nextSession.pickerMonth).toBe(9);
  });

  it('returns a calendar goto command for calendar date picker selections', () => {
    const session = openPicker(
      initializePlannerCalendarSession({
        today: new Date(2026, 4, 26),
        viewMode: 'Day',
        surfaceMode: 'calendar',
        timelineRangeDays: 28,
      }),
    );

    const result = pickDate(session, {
      year: 2026,
      month: 5,
      day: 18,
      viewMode: 'Day',
      surfaceMode: 'calendar',
    });

    expect(result.session.pickerOpen).toBe(false);
    expect(result.command.gotoDate).toEqual(new Date(2026, 5, 18));
    expect(result.session.calendarState).toBe(session.calendarState);
  });

  it('applies direct timeline range state for timeline date picker selections', () => {
    const session = openPicker(
      initializePlannerCalendarSession({
        today: new Date(2026, 4, 26),
        viewMode: 'Month',
        surfaceMode: 'timeline',
        timelineRangeDays: 14,
      }),
    );

    const result = pickDate(session, {
      year: 2026,
      month: 6,
      day: 15,
      viewMode: 'Month',
      surfaceMode: 'timeline',
    });

    expect(result.command.gotoDate).toBeUndefined();
    expect(result.session.pickerOpen).toBe(false);
    expect(result.session.calendarState).toEqual({
      currentDate: new Date(2026, 6, 15),
      rangeStart: '2026-07-12',
      rangeEnd: '2026-07-26',
    });
  });

  it('opens multi-day calendar selections as all-day planner events', () => {
    const session = initializePlannerCalendarSession({
      today: new Date(2026, 4, 26),
      viewMode: 'Month',
      surfaceMode: 'calendar',
      timelineRangeDays: 28,
    });
    const range = {
      start: new Date(2026, 6, 6),
      end: new Date(2026, 6, 10),
      allDay: true,
    };

    const eventSession = openPlannerEventCreate(session, range);

    expect(eventSession.plannerEventModalOpen).toBe(true);
    expect(eventSession.plannerEventId).toBeNull();
    expect(eventSession.plannerEventRange).toBe(range);
  });

  it('opens single-day all-day selections with the all-day mode off by default', () => {
    const session = initializePlannerCalendarSession({
      today: new Date(2026, 4, 26),
      viewMode: 'Month',
      surfaceMode: 'calendar',
      timelineRangeDays: 28,
    });

    const eventSession = openPlannerEventCreate(
      session,
      {
        start: new Date(2026, 6, 6),
        end: new Date(2026, 6, 7),
        allDay: true,
      },
      new Date(2026, 6, 1, 10, 12),
    );

    expect(eventSession.plannerEventRange).toEqual({
      start: new Date(2026, 6, 6, 11),
      end: new Date(2026, 6, 6, 12),
      allDay: false,
    });
  });

  it('opens new planner events with the all-day mode off by default', () => {
    const session = initializePlannerCalendarSession({
      today: new Date(2026, 4, 26),
      viewMode: 'Month',
      surfaceMode: 'calendar',
      timelineRangeDays: 28,
    });

    const eventSession = openPlannerEventCreate(
      session,
      undefined,
      new Date(2026, 6, 1, 10, 12),
    );

    expect(eventSession.plannerEventRange).toEqual({
      start: new Date(2026, 4, 26, 11),
      end: new Date(2026, 4, 26, 12),
      allDay: false,
    });
  });

  it('clears event query intent when closing the planner event modal', () => {
    const session = {
      ...initializePlannerCalendarSession({
        today: new Date(2026, 4, 26),
        viewMode: 'Month',
        surfaceMode: 'calendar',
        timelineRangeDays: 28,
      }),
      plannerEventModalOpen: true,
      plannerEventId: 'event-1',
    };

    const result = closePlannerEventModal(session, {
      hasEventQueryIntent: true,
    });

    expect(result.session.plannerEventModalOpen).toBe(false);
    expect(result.session.plannerEventId).toBeNull();
    expect(result.command.clearEventQueryIntent).toBe(true);
  });
});
