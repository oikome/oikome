; Copyright 2025 The Oikome Authors
;
; Licensed under the Apache License, Version 2.0 (the "License");
; you may not use this file except in compliance with the License.
; You may obtain a copy of the License at
;
;     http://www.apache.org/licenses/LICENSE-2.0
;
; Unless required by applicable law or agreed to in writing, software
; distributed under the License is distributed on an "AS IS" BASIS,
; WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
; See the License for the specific language governing permissions and
; limitations under the License.

; Hooks of the Tauri NSIS installer (tauri.bundle.windows.conf.json).
;
; Windows cannot replace or delete a program that is running, and the data
; center (oikome.exe) keeps running after the app's window closes. Before an
; update or reinstall replaces it, and before the uninstaller removes it, the
; app already installed stops the data center cleanly. The uninstaller also
; takes the app's folder off the account's PATH, which the app put there
; when the owner installed the oikome command.

!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$INSTDIR\${MAINBINARYNAME}.exe" 0 +2
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --stop-data-center'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --stop-data-center'
  ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-command-line'
!macroend
