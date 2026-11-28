[Info]
Title=Waterfox Cache
BrowserID=Waterfox
Description=Cleans Waterfox cache2, jumpListCache, and thumbnails across all profiles.
Risk=Safe

[Files]
Task=TaskKill|waterfox.exe|WARNING
File1=DeleteDir|$MozillaProfileCache$\cache2\entries
File2=DeleteDir|$MozillaProfileCache$\jumpListCache
File3=DeleteDir|$MozillaProfileCache$\thumbnails
