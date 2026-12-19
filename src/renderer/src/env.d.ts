/// <reference types="vite/client" />

import type { ConverterApi } from '../../shared/types';

declare global {
  const __APP_VERSION__: string;

  interface Window {
    api: ConverterApi;
  }
}

export {};
