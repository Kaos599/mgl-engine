//! Space accounting adapted from Admission.kt and utils/admission.ts.
//! Resolve volume identities in the host. An unknown target should be
//! budgeted conservatively, as if staging and delivery share the disk.

/// A tight fit leaves less than 1 GiB over the reserve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Fits,
    Tight,
    DoesntFit,
}

/// Space available to the queue on a single volume, in bytes.
#[derive(Debug, Clone, Copy)]
pub struct Volume {
    pub free: u64,
    /// Sum of outstanding writes from other transfers on this volume.
    pub pending: u64,
    /// Typically [crate::reserve_bytes] applied to the volume capacity.
    pub reserve: u64,
}

impl Volume {
    /// For a staged transfer on separate drives, check each volume
    /// independently. Use two copies if the files can coexist on one drive.
    pub fn admit(self, selection: u64, two_copies: bool) -> Admission {
        let required = u128::from(selection) * if two_copies { 2 } else { 1 }
            + u128::from(self.pending)
            + u128::from(self.reserve);
        let Some(left) = u128::from(self.free).checked_sub(required) else {
            return Admission::DoesntFit;
        };
        if left < 1 << 30 {
            Admission::Tight
        } else {
            Admission::Fits
        }
    }
}

/// Delivery still owed to a second location. Credit only bytes proven usable
/// on that destination even if a temporary file cannot be renamed.
#[derive(Debug, Clone, Copy)]
pub enum Delivery {
    None,
    Pending { credited: u64 },
    Retry,
}

/// Writes that can proceed without an explicit resume by the user.
#[derive(Debug, Clone, Copy)]
pub enum WriteState {
    Writing,
    /// A retry has been scheduled.
    Retrying,
    Verifying,
    Finished(Delivery),
    /// Includes manual pause, permanent failure and waiting for new credentials.
    Stopped,
}

/// Outstanding writes for an HTTP download or the selected torrent files.
#[derive(Debug, Clone, Copy)]
pub struct Demand {
    pub size: Option<u64>,
    pub downloaded: u64,
    pub state: WriteState,
}

impl Demand {
    /// Remaining bytes on the download volume. Unknown length reserves zero.
    pub fn pending(self) -> u64 {
        match self.state {
            WriteState::Writing | WriteState::Retrying => self
                .size
                .unwrap_or_default()
                .saturating_sub(self.downloaded),
            _ => 0,
        }
    }
    /// Additional bytes on the delivery volume if staging to it.
    pub fn copy_owed(self) -> u64 {
        let size = self.size.unwrap_or_default();
        match self.state {
            WriteState::Stopped | WriteState::Finished(Delivery::None) => 0,
            WriteState::Finished(Delivery::Pending { credited }) if credited <= size => {
                size - credited
            }
            _ => size,
        }
    }
}
