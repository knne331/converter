import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type {
  CategoryId,
  ConvertRequest,
  ConvertResult,
  DescribeResult,
  ConverterApi,
  OutputFile,
  ProgressEvent,
  SaveResult,
  SelectResult,
} from '../../shared/types';

const api: ConverterApi = {
  selectFiles: (category: CategoryId) => invoke<SelectResult>('select_files', { category }),
  describePaths: (paths: string[]) => invoke<DescribeResult>('describe_paths', { paths }),
  getThumbnail: (path: string) => invoke<string | null>('get_thumbnail', { path }),
  convertFile: (request: ConvertRequest) => invoke<ConvertResult>('convert_file', { request }),
  onConvertProgress: (callback) => {
    let unlisten: UnlistenFn | undefined;
    let disposed = false;
    void listen<ProgressEvent>('convert:progress', (event) => callback(event.payload))
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
  },
  saveOutput: (output: OutputFile, startDir?: string) =>
    invoke<SaveResult>('save_output', { output, startDir: startDir ?? null }),
  saveOutputs: (outputs: OutputFile[], startDir?: string) =>
    invoke<SaveResult>('save_outputs', { outputs, startDir: startDir ?? null }),
  saveOutputsToFolder: (outputs: OutputFile[], folder: string) =>
    invoke<SaveResult>('save_outputs_to_folder', { outputs, folder }),
  chooseFolder: (startDir?: string) =>
    invoke<string | null>('choose_folder', { startDir: startDir ?? null }),
  showInFolder: (path: string) => invoke<void>('show_in_folder', { path }),
  openFolder: (path: string) => invoke<void>('open_folder', { path }),
  cancelConversion: () => invoke<void>('cancel_conversion'),
};

window.api = api;

export interface FileDropHandlers {
  onEnter: () => void;
  onLeave: () => void;
  onDrop: (paths: string[]) => void;
}

/** Listen to files and folders dropped onto the Tauri window. */
export async function onFileDrop(handlers: FileDropHandlers): Promise<UnlistenFn> {
  const unlisten = await getCurrentWebview().onDragDropEvent((event) => {
    const payload = event.payload;
    if (payload.type === 'enter') handlers.onEnter();
    else if (payload.type === 'leave') handlers.onLeave();
    else if (payload.type === 'drop') handlers.onDrop(payload.paths);
  });

  return () => {
    void unlisten();
  };
}
