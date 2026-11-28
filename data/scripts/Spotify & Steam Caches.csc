[Info]
Title=Spotify & Steam Caches
Description=Cleans Spotify streaming/browser cache and Steam web browser/httpcache without affecting downloaded games, saves, or playlists.
Risk=Safe

[Files]
File1=DeleteDir|%LocalAppData%\Spotify\Data
File2=DeleteDir|%LocalAppData%\Spotify\Browser\Cache\Cache_Data
File3=DeleteDir|%LocalAppData%\Steam\htmlcache\Cache\Cache_Data
File4=DeleteDir|%ProgramFiles(x86)%\Steam\appcache\httpcache
File5=DeleteDir|%ProgramFiles(x86)%\Steam\logs
