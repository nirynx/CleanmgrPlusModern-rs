[Info]
Title=Telegram, WhatsApp & Zoom Cache
Description=Cleans regenerable Telegram Desktop cache/temp, WhatsApp UWP cache, Zoom CEF cache/logs, and OBS Browser cache without touching messages or logins.
Risk=Safe

[Files]
File1=DeleteDir|%AppData%\Telegram Desktop\tdata\user_data\cache
File2=DeleteDir|%AppData%\Telegram Desktop\tdata\temp
File3=DeleteDir|%LocalAppData%\Packages\*WhatsApp*\LocalCache
File4=DeleteDir|%LocalAppData%\Packages\*WhatsApp*\TempState
File5=DeleteDir|%AppData%\Zoom\logs
File6=DeleteDir|%AppData%\Zoom\data\cefcache
File7=DeleteDir|%AppData%\obs-studio\logs
File8=DeleteDir|%AppData%\obs-studio\crashes
File9=DeleteDir|%AppData%\obs-studio\plugin_config\obs-browser\Cache
