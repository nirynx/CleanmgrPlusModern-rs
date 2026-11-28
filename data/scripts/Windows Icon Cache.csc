[Info]
Title=Windows Icon Cache
Description=Rebuilds the Windows Explorer Icon Cache Database (iconcache_*.db and IconCache.db) and refreshes via ie4uinit.exe.
Warning=Explorer may need a restart for all icon updates to appear.
Risk=Safe

[Files]
Task1=Exec|%WinDir%\System32\ie4uinit.exe -show
File1=DeleteFile|%LocalAppData%\IconCache.db
File2=DeleteFile|%LocalAppData%\Microsoft\Windows\Explorer\iconcache_*.db
