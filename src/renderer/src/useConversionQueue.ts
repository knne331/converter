import { useCallback, useState } from 'react';
import type { CategoryId, OutputFile } from '../../shared/types';
import type { WorkFile } from './types';

const RESET_FIELDS: Partial<WorkFile> = {
  status: 'queued',
  progress: 0,
  progressLabel: undefined,
  outputs: undefined,
  savedFolder: undefined,
  savedOutputIndexes: undefined,
  meta: undefined,
  error: undefined,
};

type FilePatch = Partial<WorkFile> | ((file: WorkFile) => Partial<WorkFile>);

/** Owns the file queue and keeps every status transition in one place. */
export function useConversionQueue() {
  const [files, setFiles] = useState<WorkFile[]>([]);

  const patchFile = useCallback((id: string, patch: FilePatch) => {
    setFiles((previous) =>
      previous.map((file) => {
        if (file.id !== id) return file;
        const changes = typeof patch === 'function' ? patch(file) : patch;
        return { ...file, ...changes };
      }),
    );
  }, []);

  const addFiles = useCallback((additions: WorkFile[]) => {
    setFiles((previous) => [...previous, ...additions]);
  }, []);

  const removeFile = useCallback((id: string) => {
    setFiles((previous) => previous.filter((file) => file.id !== id));
  }, []);

  const clearCategory = useCallback((category: CategoryId) => {
    setFiles((previous) => previous.filter((file) => file.category !== category));
  }, []);

  const beginFile = useCallback(
    (id: string) => {
      patchFile(id, {
        ...RESET_FIELDS,
        status: 'working',
        progress: 4,
        progressLabel: 'Wird vorbereitet…',
      });
    },
    [patchFile],
  );

  const finishFile = useCallback(
    (id: string, outputs: OutputFile[], meta?: string) => {
      patchFile(id, { ...RESET_FIELDS, status: 'done', progress: 100, outputs, meta });
    },
    [patchFile],
  );

  const failFile = useCallback(
    (id: string, message: string) => {
      patchFile(id, { ...RESET_FIELDS, status: 'error', error: message });
    },
    [patchFile],
  );

  const changeTarget = useCallback(
    (id: string, target: string) => {
      patchFile(id, { ...RESET_FIELDS, target });
    },
    [patchFile],
  );

  const resetWhere = useCallback((predicate: (file: WorkFile) => boolean) => {
    setFiles((previous) =>
      previous.map((file) => (predicate(file) ? { ...file, ...RESET_FIELDS } : file)),
    );
  }, []);

  const requeueFile = useCallback(
    (id: string) => {
      patchFile(id, { ...RESET_FIELDS });
    },
    [patchFile],
  );

  const updateProgress = useCallback(
    (id: string, progress: number, label?: string) => {
      patchFile(id, (file) =>
        file.status === 'working'
          ? { progress, progressLabel: label ?? file.progressLabel }
          : {},
      );
    },
    [patchFile],
  );

  return {
    files,
    addFiles,
    removeFile,
    clearCategory,
    patchFile,
    beginFile,
    finishFile,
    failFile,
    changeTarget,
    resetWhere,
    requeueFile,
    updateProgress,
  };
}
