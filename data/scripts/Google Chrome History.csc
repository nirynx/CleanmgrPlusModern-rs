[Info]
Title=Google Chrome History
Description=Cleans Google Chrome browsing history, visited links, and session files across profiles. Preserves saved passwords and bookmarks.
Warning=This removes browsing history and open tab session restore files in Chrome.
Confirm=1
Risk=Caution

[Files]
Task=TaskKill|chrome.exe|WARNING
File1=DeleteFile|%LocalAppData%\Google\Chrome\User Data\Default\History*
File2=DeleteFile|%LocalAppData%\Google\Chrome\User Data\Default\Visited Links
File3=DeleteFile|%LocalAppData%\Google\Chrome\User Data\Default\Top Sites*
File4=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Default\Sessions
File5=DeleteFile|%LocalAppData%\Google\Chrome\User Data\Profile *\History*
File6=DeleteFile|%LocalAppData%\Google\Chrome\User Data\Profile *\Visited Links
File7=DeleteDir|%LocalAppData%\Google\Chrome\User Data\Profile *\Sessions
