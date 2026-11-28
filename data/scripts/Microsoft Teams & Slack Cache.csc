[Info]
Title=Microsoft Teams & Slack Cache
Description=Cleans Microsoft Teams (New & Classic) and Slack regenerable WebView2/Chromium caches and logs while keeping account authentication intact.
Risk=Safe

[Files]
File1=DeleteDir|%LocalAppData%\Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\Logs
File2=DeleteDir|%LocalAppData%\Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\EBWebView\Default\Cache\Cache_Data
File3=DeleteDir|%AppData%\Microsoft\Teams\Cache
File4=DeleteDir|%AppData%\Microsoft\Teams\GPUCache
File5=DeleteDir|%AppData%\Microsoft\Teams\logs
File6=DeleteDir|%AppData%\Slack\Cache\Cache_Data
File7=DeleteDir|%AppData%\Slack\Code Cache
File8=DeleteDir|%AppData%\Slack\GPUCache
