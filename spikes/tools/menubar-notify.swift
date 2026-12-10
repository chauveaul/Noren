// Tells running apps the menu bar auto-hide preference changed (what System Settings posts).
import Foundation
DistributedNotificationCenter.default().postNotificationName(
    NSNotification.Name("AppleInterfaceMenuBarHidingChangedNotification"),
    object: nil, userInfo: nil, deliverImmediately: true)
