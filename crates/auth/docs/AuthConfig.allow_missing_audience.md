Accept a token that has no `aud` claim even though [`AuthConfig::audience`] is
set. Defaults to `false`.

With `false`, a configured audience makes `aud` mandatory and a token without
it is [`AuthError::Invalid`]. With `true`, only a present `aud` is compared, so
a wrong value is still rejected. Has no effect when `audience` is `None`.
