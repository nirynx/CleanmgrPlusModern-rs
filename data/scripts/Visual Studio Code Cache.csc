[Info]
Title=Visual Studio Code Cache
Description=Cleans VS Code regenerable Cache, CachedData, CachedExtensionVSIXs, GPUCache, and logs without touching user settings, keybindings, workspaces, or installed extensions.
Risk=Safe

[Files]
File1=Detect|%AppData%\Code
File2=DeleteDir|%AppData%\Code\Cache\Cache_Data
File3=DeleteDir|%AppData%\Code\CachedData
File4=DeleteDir|%AppData%\Code\CachedExtensionVSIXs
File5=DeleteDir|%AppData%\Code\GPUCache
File6=DeleteDir|%AppData%\Code\logs
