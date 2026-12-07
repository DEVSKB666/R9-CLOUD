/// <reference types="vite/client" />
/** package.json version, the same as tauri.conf.json (a test keeps them equal). */
declare const __APP_VERSION__: string;
// Chromium's optional scroll-driven timeline; Glassy UI feature-detects it on WebKit.
declare class ViewTimeline extends AnimationTimeline {
 constructor(options?: {subject?:Element;axis?:'block'|'inline'|'x'|'y'});
 readonly startOffset:CSSUnitValue;
 readonly endOffset:CSSUnitValue;
 readonly source:Element|null;
}
