; Uninstall: remove this app's own Chrome native-messaging registration
; (created when Browser activity is turned on). Only this one key is removed;
; other programs' entries under NativeMessagingHosts are left alone.
!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\app.digitaltimemachine.browser"
!macroend
