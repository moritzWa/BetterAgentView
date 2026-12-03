use framework "AppKit"
use scripting additions

on launchIdentity()
    set instances to current application's NSRunningApplication's runningApplicationsWithBundleIdentifier:"com.google.Chrome"
    if (instances's |count|() as integer) is 0 then return ""
    if (instances's |count|() as integer) is not 1 then error "More than one Chrome instance is running"
    set browserApp to instances's firstObject()
    return (browserApp's processIdentifier() as text) & ":" & ((browserApp's launchDate()'s timeIntervalSince1970()) as text)
end launchIdentity

on run argv
    set operation to item 1 of argv
    set epoch to my launchIdentity()
    if operation is "create" then
        if epoch is "" then
            tell application id "com.google.Chrome" to launch
            set epoch to my launchIdentity()
            if epoch is "" then error "Chrome did not start"
        end if
        tell application id "com.google.Chrome"
            set ownedWindow to make new window
            return epoch & " " & (id of ownedWindow) & " " & (id of active tab of ownedWindow)
        end tell
    end if
    if epoch is "" or epoch is not (item 2 of argv) then return "gone"
    set windowKey to item 3 of argv
    set tabKey to item 4 of argv
    set expectedURL to item 5 of argv
    set bringForward to (item 6 of argv) is "yes"
    set ownedOriginPrefix to item 7 of argv
    tell application id "com.google.Chrome"
        try
            set ownedWindow to window id windowKey
            if (mode of ownedWindow) is not "normal" then return "gone"
            set ownedTab to tab id tabKey of ownedWindow
            set actualURL to URL of ownedTab
        on error messageText number errorCode
            if errorCode is -1728 or errorCode is -1719 then return "gone"
            error messageText number errorCode
        end try
        if epoch is not (my launchIdentity()) then return "gone"
        set isEmptyTab to (actualURL is "chrome://newtab/" or actualURL is "about:blank" or actualURL is "")
        considering case
            set sameURL to actualURL is expectedURL
            set sameApp to (ownedOriginPrefix is not "" and actualURL starts with ownedOriginPrefix)
        end considering
        if operation is "navigate" or operation is "reload" then
            if operation is "reload" and sameURL then
                reload ownedTab
            else if operation is "navigate" and isEmptyTab then
                set URL of ownedTab to expectedURL
            else
                return "gone"
            end if
            if bringForward then
                if (count of tabs of ownedWindow) is 1 then set index of ownedWindow to 1
                activate
            end if
        else if operation is "close" then
            if not sameURL and not sameApp then return "gone"
            close ownedTab
            if exists (tab id tabKey of window id windowKey) then error "Chrome did not close the private tab"
        else
            error "Unknown artifact operation"
        end if
        return "ok"
    end tell
end run
