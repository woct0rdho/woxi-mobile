// The single browser global the native shell installs on `window` via AndroidX
// `WebViewCompat.addWebMessageListener` (origin-pinned to `https://woxi.local`).

export {};

declare global {
  interface Window {
    WoxiBridge?: {
      postMessage: (message: string | ArrayBuffer) => void;
      addEventListener: (type: "message", listener: (event: { data: unknown }) => void) => void;
      removeEventListener?: (type: "message", listener: (event: { data: unknown }) => void) => void;
    };
  }
}
