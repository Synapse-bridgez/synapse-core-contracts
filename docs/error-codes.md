# Error Codes

This document lists the contract error codes returned by the storage upgrade restoration module.

| Code | Variant | Description |
| --- | --- | --- |
| 1 | `NoSignersRegistered` | `quorum_met` was called but no relay signers have been registered in the signer set. |
| 2 | `ThresholdNotSet` | `quorum_met` was called but the relay threshold has not been configured. |
| 3 | `InsufficientSigners` | The relay signer set did not reach the required threshold. The error includes the count of valid signers and the required threshold. |
