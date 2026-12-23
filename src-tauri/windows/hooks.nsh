; R9 CLOUD installer hooks (Tauri NSIS).
; Before 0.2.0 the app's id was studio.samplevault.desktop. The product name and
; publisher did not change, so this install replaces the old one in place; the
; app moves its own data on first launch. Here the WebView data (settings kept
; by the page, such as finished setup) is copied across once, so returning users
; do not see first-run setup again. The old folder is left untouched.
!macro NSIS_HOOK_POSTINSTALL
  ${IfNot} ${FileExists} "$LOCALAPPDATA\com.r9clubradio.r9cloud\EBWebView\*.*"
    ${If} ${FileExists} "$LOCALAPPDATA\studio.samplevault.desktop\EBWebView\*.*"
      CreateDirectory "$LOCALAPPDATA\com.r9clubradio.r9cloud"
      CopyFiles /SILENT "$LOCALAPPDATA\studio.samplevault.desktop\EBWebView" "$LOCALAPPDATA\com.r9clubradio.r9cloud"
    ${EndIf}
  ${EndIf}
  ; Windows caches app icons: shortcuts and the taskbar keep showing the
  ; previous icon after an update until the cache is told to refresh.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  nsExec::Exec '"$SYSDIR\ie4uinit.exe" -show'
!macroend
