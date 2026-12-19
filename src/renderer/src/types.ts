import type { CategoryId, FileStatus, OutputFile } from '../../shared/types';

export interface WorkFile {
  id: string;
  path: string;
  name: string;
  size: number;
  /** Canonical input format, for example "jpg". */
  format: string;
  category: CategoryId;
  target: string;
  status: FileStatus;
  progress: number;
  progressLabel?: string;
  outputs?: OutputFile[];
  /** Destination folder when all outputs were already saved automatically or manually. */
  savedFolder?: string;
  /** Indexes in `outputs` that are already saved after a partial save. */
  savedOutputIndexes?: number[];
  meta?: string;
  error?: string;
  thumbnail?: string;
}

export type ToastKind = 'success' | 'error' | 'info';

export interface ToastAction {
  label: string;
  onClick: () => void;
}

export interface ToastItem {
  id: string;
  kind: ToastKind;
  message: string;
  action?: ToastAction;
}
