[Info]
Title=Vivaldi Cache
Description=Cleans Vivaldi cache, Code Cache, and GPUCache across profiles.
Risk=Safe

[Files]
Task=TaskKill|vivaldi.exe|WARNING
File1=DeleteDir|%LocalAppData%\Vivaldi\User Data\Default\Cache\Cache_Data
File2=DeleteDir|%LocalAppData%\Vivaldi\User Data\Default\Code Cache
File3=DeleteDir|%LocalAppData%\Vivaldi\User Data\Default\GPUCache
File4=DeleteDir|%LocalAppData%\Vivaldi\User Data\Profile *\Cache\Cache_Data
File5=DeleteDir|%LocalAppData%\Vivaldi\User Data\ShaderCache
