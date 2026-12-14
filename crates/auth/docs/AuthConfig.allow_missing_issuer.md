Accept a token that has no `iss` claim even though [`AuthConfig::issuer`] is
set. Defaults to `false`.

With `false`, a configured issuer makes `iss` mandatory and a token without it
is [`AuthError::Invalid`]. With `true`, only a present `iss` is compared, so a
wrong value is still rejected. Has no effect when `issuer` is `None`.
