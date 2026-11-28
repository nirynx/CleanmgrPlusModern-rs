[Info]
Title=Mozilla Firefox Cache
BrowserID=Mozilla\Firefox
Description=Cleans Mozilla Firefox cache2, jumpListCache, thumbnails, and startupCache across ALL Firefox profiles.
Risk=Safe

[Files]
Task=TaskKill|firefox.exe|WARNING
File1=DeleteDir|$MozillaProfileCache$\cache2\entries
File2=DeleteDir|$MozillaProfileCache$\jumpListCache
File3=DeleteDir|$MozillaProfileCache$\thumbnails
File4=DeleteDir|$MozillaProfileCache$\startupCache
