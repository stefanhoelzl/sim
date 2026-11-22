//! A bus party's contribution (specs/planned/interface-nets.md "Shared types").

/// What a party of a bus net contributes (specs/planned/bus-behavior.md).
///
/// It starts a transfer, replies to a request, or aborts. Stream nets have no replies (`R` = [`NoReply`], for
/// example [`crate::UartDrive`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BusDrive<S, R> {
    /// A transfer starts now.
    Start(S),
    /// A reply to the request of the transfer in flight.
    Reply(R),
    /// The sender was reset, disabled or powered off: the transfer in flight is truncated (B8).
    Abort,
}

/// The reply of a stream net, which has none (no value of it exists): the `R` of [`BusDrive`] for a stream, such as
/// [`crate::UartDrive`], serde like every port value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum NoReply {}
