import { describe, expect, it } from 'vitest';

import {
  DM_MAX_ATTACHMENT_BYTES,
  DM_ROUTE_ID_MAX_LENGTH,
  dmRoutes,
  isDmAttachmentUploadFileAllowed,
  isDmRouteId,
  normalizeDmLimit,
  resolveDmAttachmentUrl,
} from './dm-routes';

describe('DM route contract helpers', () => {
  it('builds route paths with shared segment and limit policy', () => {
    expect(dmRoutes.conversation('conversation-1')).toBe(
      '/v1/dm/conversations/conversation-1',
    );
    expect(dmRoutes.conversationParticipant('c1', 'u2')).toBe(
      '/v1/dm/conversations/c1/participants/u2',
    );
    expect(
      dmRoutes.listMessages('c1', {
        limit: 80,
        before: new Date('2026-05-20T01:02:03.000Z'),
      }),
    ).toBe(
      '/v1/dm/conversations/c1/messages?limit=80&before=2026-05-20T01%3A02%3A03.000Z',
    );
    expect(dmRoutes.messageAttachments('c1')).toBe(
      '/v1/dm/conversations/c1/attachments',
    );
    expect(dmRoutes.attachmentDownload('attachment-1')).toBe(
      '/v1/dm/attachments/attachment-1/download',
    );
    expect(dmRoutes.attachmentPreview('attachment-1')).toBe(
      '/v1/dm/attachments/attachment-1/preview',
    );
    expect(dmRoutes.conversationParticipants('c1')).toBe(
      '/v1/dm/conversations/c1/participants',
    );
    expect(dmRoutes.leaveConversation('c1')).toBe(
      '/v1/dm/conversations/c1/participants/me',
    );
    expect(dmRoutes.markRead('c1')).toBe('/v1/dm/conversations/c1/read');
    expect(dmRoutes.listMessages('c1')).toBe(
      '/v1/dm/conversations/c1/messages?limit=50',
    );
    expect(dmRoutes.users({ q: '김 개발', limit: 20 })).toBe(
      '/v1/dm/users?q=%EA%B9%80+%EA%B0%9C%EB%B0%9C&limit=20',
    );
  });

  it('keeps route IDs as short URL path segments', () => {
    expect(isDmRouteId('a'.repeat(DM_ROUTE_ID_MAX_LENGTH))).toBe(true);
    expect(isDmRouteId('')).toBe(false);
    expect(isDmRouteId('a'.repeat(DM_ROUTE_ID_MAX_LENGTH + 1))).toBe(false);
    expect(isDmRouteId('space id')).toBe(false);
    expect(isDmRouteId('c/1')).toBe(false);
    expect(isDmRouteId('c\\1')).toBe(false);
    expect(isDmRouteId('%2e')).toBe(false);
    expect(() => dmRoutes.messages('c/1')).toThrow('DM route id');
    expect(() => dmRoutes.attachmentDownload('a/b')).toThrow('DM route id');
  });

  it('normalizes query limits within the API contract range', () => {
    expect(normalizeDmLimit(1)).toBe(1);
    expect(normalizeDmLimit(100)).toBe(100);
    expect(() => normalizeDmLimit(0)).toThrow(RangeError);
    expect(() => normalizeDmLimit(101)).toThrow(RangeError);
    expect(() => normalizeDmLimit(1.5)).toThrow(RangeError);
  });
});

describe('DM attachment policy helpers', () => {
  // miy: attachment URLs are app file paths read with runtime.fileApi.
  it('resolves only DM attachment file paths without fragments', () => {
    expect(resolveDmAttachmentUrl('/dm/attachments/a/content')).toBe(
      '/dm/attachments/a/content',
    );
    expect(
      resolveDmAttachmentUrl('/dm/attachments/a/content?disposition=inline'),
    ).toBe('/dm/attachments/a/content?disposition=inline');
    expect(
      resolveDmAttachmentUrl('https://cdn.example.test/dm/attachments/a/content'),
    ).toBeNull();
    expect(resolveDmAttachmentUrl('//cdn.example.test/dm/attachments/a/content')).toBeNull();
    expect(resolveDmAttachmentUrl('/dm/attachments/a/edit')).toBeNull();
    expect(resolveDmAttachmentUrl('/v1/users/me')).toBeNull();
    expect(resolveDmAttachmentUrl('/dm/attachments/a/content#fragment')).toBeNull();
    expect(resolveDmAttachmentUrl('/dm/attachments/a/content?x=1')).toBeNull();
    expect(resolveDmAttachmentUrl('/dm/attachments/a%2Fb/content')).toBeNull();
  });

  it('allows attachments up to the upload size limit', () => {
    expect(DM_MAX_ATTACHMENT_BYTES).toBe(10 * 1024 * 1024);
    expect(isDmAttachmentUploadFileAllowed({ size: 0 })).toBe(true);
    expect(
      isDmAttachmentUploadFileAllowed({ size: DM_MAX_ATTACHMENT_BYTES }),
    ).toBe(true);
    expect(
      isDmAttachmentUploadFileAllowed({ size: DM_MAX_ATTACHMENT_BYTES + 1 }),
    ).toBe(false);
    expect(isDmAttachmentUploadFileAllowed({ size: -1 })).toBe(false);
    expect(
      isDmAttachmentUploadFileAllowed({ size: Number.POSITIVE_INFINITY }),
    ).toBe(false);
  });
});
