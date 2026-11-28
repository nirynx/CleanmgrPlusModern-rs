[Info]
Title=Brave Browser Cache
Description=Cleans Brave Browser cache, Code Cache, GPUCache, and ShaderCache across all profiles while preserving Brave Rewards, bookmarks, and passwords.
Risk=Safe

[Files]
Task=TaskKill|brave.exe|WARNING
File1=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\Default\Cache\Cache_Data
File2=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\Default\Code Cache
File3=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\Default\GPUCache
File4=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\Profile *\Cache\Cache_Data
File5=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\Profile *\Code Cache
File6=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\ShaderCache
File7=DeleteDir|%LocalAppData%\BraveSoftware\Brave-Browser\User Data\GrShaderCache
