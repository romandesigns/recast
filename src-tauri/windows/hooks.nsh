; Installer hooks (bundle.windows.nsis.installerHooks in tauri.conf.json).
;
; recast keeps its own output folder, Documents\recast. Created here so it
; exists from the moment of install; the app re-creates it on launch if it
; has been deleted since (settings.rs), and it can be changed from the
; folder menu in the app's header. Uninstalling leaves it alone: it holds
; the user's converted files, not program files.

!macro NSIS_HOOK_POSTINSTALL
  CreateDirectory "$DOCUMENTS\recast"
!macroend
