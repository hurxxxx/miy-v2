import type { components } from '../../api.generated';
import { useCallback, useMemo, useRef } from 'react';
import { requestId } from '@miy/ui';

import { ApiRequestError, apiFetchJson } from '../api/client';
import { i18n } from '../i18n';
import { useRuntime } from '../runtime/runtime-context';

/** Reserve a media file, stream its bytes through the file gateway, and resolve its ID for display in the editor. */
export type MediaUploadResponse = components['schemas']['UploadResponse'];

export function useMediaUpload() {
  const runtime = useRuntime();
  const { api, fileApi } = runtime;
  const requestIds = useRef(new WeakMap<File, string>());

  const uploadFile = useCallback(
    async (file: File): Promise<string> => {
      const id = requestIds.current.get(file) ?? requestId();
      requestIds.current.set(file, id);
      let reserved: MediaUploadResponse | undefined;
      const upload = async () => {
        reserved ??= await apiFetchJson<MediaUploadResponse>(
          '/v1/media/upload',
          api,
          {
            method: 'POST',
            body: JSON.stringify({
              requestId: id,
              name: file.name || 'image',
              mime: file.type,
              size: file.size,
            } satisfies components['schemas']['UploadRequest']),
          },
        );
        if (reserved.status === 'ready' || reserved.status === 'attached') {
          return reserved.url;
        }
        const response = await fileApi(
          `/media/${encodeURIComponent(reserved.id)}/content`,
          {
            method: 'PUT',
            body: file,
            headers: { 'Content-Type': 'application/octet-stream' },
          },
        );
        if (!response.ok) {
          throw new ApiRequestError(
            response.status,
            i18n.t('apps:community.editor.imageUploadFailed'),
          );
        }
        return reserved.url;
      };

      try {
        return await upload();
      } catch (error) {
        if ((error instanceof Error && error.name === 'AbortError') ||
            (error instanceof ApiRequestError && error.status > 0 && error.status < 500)) {
          throw error;
        }
        // Replay an uncertain reservation or transfer against the original
        // request. The server returns the state even after storing the bytes.
        return upload();
      }
    },
    [api, fileApi],
  );

  const resolveFileUrl = useCallback(
    async (url: string): Promise<string> => {
      if (!url.startsWith('media:')) return url;
      const id = url.slice('media:'.length);
      try {
        const response = await fileApi(
          `/media/${encodeURIComponent(id)}/content`,
        );
        if (!response.ok) return url;
        return URL.createObjectURL(await response.blob());
      } catch {
        return url;
      }
    },
    [fileApi],
  );

  return useMemo(
    () => ({ uploadFile, resolveFileUrl }),
    [resolveFileUrl, uploadFile],
  );
}
