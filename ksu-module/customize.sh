#!/system/bin/sh
ui_print "========================================="
ui_print " Droidspaces Console (ds-console) v0.1.4"
ui_print "========================================="
ui_print "- Setting permissions..."
set_perm_recursive "$MODPATH" 0 0 0755 0644
set_perm "$MODPATH/bin/ds-console" 0 0 0755
set_perm "$MODPATH/service.sh" 0 0 0755
set_perm "$MODPATH/action.sh" 0 0 0755
ui_print "- Installed! Reboot or run module Action to start."
