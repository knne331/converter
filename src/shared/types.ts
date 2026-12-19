export type CategoryId = 'visual' | 'audio' | 'video' | 'text' | 'subtitle' | 'data';

export type FileStatus = 'queued' | 'working' | 'done' | 'error';

export interface FileDescriptor {
  path: string;
  name: string;
  size: number;
  /** Canonical, lower-case extension (for example "jpg" or "yaml"). */
  ext: string;
  category: CategoryId | null;
  supported: boolean;
}

export interface DescribeResult {
  files: FileDescriptor[];
  /** Number of folders that were scanned or skipped because they were empty. */
  foldersScanned: number;
  /** True when a folder contained more than the supported limit of files. */
  truncated: boolean;
}

export interface OutputFile {
  name: string;
  path: string;
  size: number;
}

export interface ConversionSettings {
  quality: number;
  maxWidth: number | null;
  pdfScale: number;
  bitrate: number;
  indent: 2 | 4;
  /** 1-based PDF page selection such as "1-3,5"; empty means all pages. */
  pages: string;
}

export interface ConvertRequest {
  id: string;
  path: string;
  name: string;
  category: CategoryId;
  inputFormat: string;
  targetFormat: string;
  settings: ConversionSettings;
}

export interface ConvertResult {
  id: string;
  ok: boolean;
  outputs?: OutputFile[];
  error?: string;
  /** Short note such as "3 Seiten". */
  meta?: string;
}

export interface ProgressEvent {
  id: string;
  progress: number;
  label?: string;
}

export interface SaveResult {
  saved: boolean;
  /** Set for a single saved output. */
  path?: string;
  /** Set when several outputs were saved into a folder. */
  folder?: string;
  count?: number;
  /** Number of files that could not be saved into the chosen folder. */
  failed?: number;
  /** Zero-based indexes of the outputs that were saved. */
  savedIndices?: number[];
}

export type SelectResult = DescribeResult;

export interface ConverterApi {
  selectFiles: (category: CategoryId) => Promise<SelectResult>;
  describePaths: (paths: string[]) => Promise<DescribeResult>;
  getThumbnail: (path: string) => Promise<string | null>;
  convertFile: (request: ConvertRequest) => Promise<ConvertResult>;
  onConvertProgress: (callback: (event: ProgressEvent) => void) => () => void;
  saveOutput: (output: OutputFile, startDir?: string) => Promise<SaveResult>;
  saveOutputs: (outputs: OutputFile[], startDir?: string) => Promise<SaveResult>;
  saveOutputsToFolder: (outputs: OutputFile[], folder: string) => Promise<SaveResult>;
  chooseFolder: (startDir?: string) => Promise<string | null>;
  showInFolder: (path: string) => Promise<void>;
  openFolder: (path: string) => Promise<void>;
  cancelConversion: () => Promise<void>;
}
