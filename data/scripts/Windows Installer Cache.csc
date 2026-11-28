[Info]
Title=Windows Installer Cache
Description=Cleans the Windows Installer baseline patch cache (%WinDir%\Installer\$PatchCache$\Managed).
Warning=Removing baseline patch caches may require original installation media during future MSI repair or patch uninstall.
Confirm=1
RequiresAdmin=1
Risk=Caution

[Files]
File1=DeleteDir|%WinDir%\Installer\$PatchCache$\Managed
