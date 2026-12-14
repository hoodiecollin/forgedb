Expected `iss`. `None` disables the issuer check.

When set, a token whose `iss` differs, or that has no `iss` claim, is
[`AuthError::Invalid`]. Set [`AuthConfig::allow_missing_issuer`] to accept a
token without the claim.
