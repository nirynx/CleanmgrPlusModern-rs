[Info]
Title=Google Chrome Cache
Description=Cleans Google Chrome disk, GPU, shader, Code Cache, and Service Worker CacheStorage across all Chrome profiles without removing logins, bookmarks, or extensions.
Author=CleanmgrPlusModern
Risk=Safe

[Files]
Task=TaskKill|chrome.exe|WARNING
File1=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\Cache\Cache_Data
File2=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\Code Cache
File3=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\GPUCache
File4=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\DawnGraphiteCache
File5=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\DawnWebGPUCache
File6=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\Service Worker\CacheStorage
File7=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\Service Worker\ScriptCache
File8=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Profile *\Cache\Cache_Data
File9=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Profile *\Code Cache
File10=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Profile *\GPUCache
File11=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Profile *\Service Worker\CacheStorage
File12=DeleteDir|%LocalAppData%\Google\Chrome\User Data\ShaderCache
File13=DeleteDir|%LocalAppData%\Google\Chrome\User Data\GrShaderCache
File14=DeleteDir|%LocalAppData%\Google\Chrome\User Data\GraphiteDawnCache
File15=DeleteDir|%LocalAppData%\Google\Chrome\User Data\BrowserMetrics
File16=DeleteFile|%LocalAppData%\Google\Chrome\User Data\BrowserMetrics-spare.pma
File17=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Crashpad\reports
