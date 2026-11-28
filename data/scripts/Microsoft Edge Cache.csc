[Info]
Title=Microsoft Edge Cache
Description=Cleans Microsoft Edge (Stable, Beta, Dev, Canary) cache, Code Cache, GPUCache, and Service Worker cache across all profiles without affecting passwords or favorites.
Risk=Safe

[Files]
Task=TaskKill|msedge.exe|WARNING
File1=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\Cache\Cache_Data
File2=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\Code Cache
File3=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\GPUCache
File4=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\DawnGraphiteCache
File5=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\DawnWebGPUCache
File6=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\Service Worker\CacheStorage
File7=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Default\Service Worker\ScriptCache
File8=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Profile *\Cache\Cache_Data
File9=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Profile *\Code Cache
File10=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Profile *\GPUCache
File11=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\ShaderCache
File12=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\GrShaderCache
File13=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\GraphiteDawnCache
File14=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\BrowserMetrics
File15=DeleteFile|%LocalAppData%\Microsoft\Edge\User Data\BrowserMetrics-spare.pma
File16=DeleteDir|%LocalAppData%\Microsoft\Edge\User Data\Crashpad\reports
File17=DeleteDir|%LocalAppData%\Microsoft\Edge SxS\User Data\Default\Cache\Cache_Data
File18=DeleteDir|%LocalAppData%\Microsoft\Edge Beta\User Data\Default\Cache\Cache_Data
File19=DeleteDir|%LocalAppData%\Microsoft\Edge Dev\User Data\Default\Cache\Cache_Data
