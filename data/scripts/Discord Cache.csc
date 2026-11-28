[Info]
Title=Discord Cache
Description=Cleans Discord regenerable Cache, Code Cache, GPUCache, and DawnCache while preserving login session and settings.
Risk=Safe

[Files]
File1=Detect|%AppData%\discord
File2=DeleteDir|%AppData%\discord\Cache\Cache_Data
File3=DeleteDir|%AppData%\discord\Code Cache
File4=DeleteDir|%AppData%\discord\GPUCache
File5=DeleteDir|%AppData%\discord\DawnGraphiteCache
File6=DeleteDir|%AppData%\discord\DawnWebGPUCache
File7=DeleteDir|%AppData%\discord\Crashpad\reports
