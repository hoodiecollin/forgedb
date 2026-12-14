Expected `aud`. `None` disables the audience check entirely.

When set, a token whose `aud` (a string, or an array with no matching element)
differs, or that has no `aud` claim, is [`AuthError::Invalid`]. Set
[`AuthConfig::allow_missing_audience`] to accept a token without the claim.
