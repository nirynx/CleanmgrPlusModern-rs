[Info]
Title=Windows Shadow Copies
Description=Removes all Volume Shadow Copies (System Restore points) across all volumes using vssadmin.
Warning=This permanently removes ALL System Restore points and Volume Shadow Copies from all volumes.
Confirm=1
RequiresAdmin=1
Risk=Caution

[Files]
Task1=Echo|%WinDir%\System32\vssadmin.exe list shadows
Task2=Exec|%WinDir%\System32\vssadmin.exe delete shadows /all /quiet
