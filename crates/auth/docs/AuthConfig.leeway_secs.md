Clock-skew allowance in seconds applied to `exp` and `nbf`: a token counts as
expired only once `exp` is more than this far in the past, and as not yet valid
only while `nbf` is more than this far in the future. A token without `nbf` is
not checked against it.

`iat` is not validated.
