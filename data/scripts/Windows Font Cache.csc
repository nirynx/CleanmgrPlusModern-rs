[Info]
Title=Windows Font Cache
Description=Rebuilds the Windows Font Cache (stops FontCache service, removes stale *.dat files, restarts FontCache).
RequiresAdmin=1
Risk=Safe

[Files]
Task1=Exec|net stop FontCache
File1=DeleteFile|%WinDir%\ServiceProfiles\LocalService\AppData\Local\FontCache\*.dat
File2=DeleteFile|%WinDir%\System32\FNTCACHE.DAT
Task2=Exec|net start FontCache
