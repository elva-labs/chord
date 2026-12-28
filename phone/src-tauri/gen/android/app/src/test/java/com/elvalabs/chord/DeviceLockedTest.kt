package com.elvalabs.chord

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceLockedTest {
    @Test fun aPhoneInUseIsNotLockedWhateverAndroidStillSays() {
        assertFalse(deviceLocked(deviceLocked = true, keyguardUp = false, screenOn = true, profile = false))
    }

    @Test fun theKeyguardOrADarkScreenKeepsItLocked() {
        assertTrue(deviceLocked(deviceLocked = true, keyguardUp = true, screenOn = true, profile = false))
        assertTrue(deviceLocked(deviceLocked = true, keyguardUp = false, screenOn = false, profile = false))
    }

    @Test fun aPhoneThatSaysItIsUnlockedIsUnlocked() {
        assertFalse(deviceLocked(deviceLocked = false, keyguardUp = true, screenOn = true, profile = false))
        assertFalse(deviceLocked(deviceLocked = false, keyguardUp = false, screenOn = false, profile = false))
    }

    @Test fun aProfileWithItsOwnLockIsLockedWhenAndroidSaysSo() {
        assertTrue(deviceLocked(deviceLocked = true, keyguardUp = false, screenOn = true, profile = true))
        assertFalse(deviceLocked(deviceLocked = false, keyguardUp = false, screenOn = true, profile = true))
    }
}
