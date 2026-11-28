[Info]
Title=Opera & Opera GX Cache
Description=Cleans Opera Stable and Opera GX cache, Code Cache, and GPUCache while preserving Speed Dial, passwords, and bookmarks.
Risk=Safe

[Files]
Task=TaskKill|opera.exe|WARNING
File1=DeleteDir|%LocalAppData%\Opera Software\Opera Stable\Cache\Cache_Data
File2=DeleteDir|%LocalAppData%\Opera Software\Opera Stable\Code Cache
File3=DeleteDir|%AppData%\Opera Software\Opera Stable\GPUCache
File4=DeleteDir|%AppData%\Opera Software\Opera Stable\ShaderCache
File5=DeleteDir|%LocalAppData%\Opera Software\Opera GX Stable\Cache\Cache_Data
File6=DeleteDir|%LocalAppData%\Opera Software\Opera GX Stable\Code Cache
File7=DeleteDir|%AppData%\Opera Software\Opera GX Stable\GPUCache
