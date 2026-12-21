import Hdb.Proofs.FitFixed
import Hdb.Proofs.FitFloating
import Hdb.Proofs.Shortened

/-!
# Proofs: DECIMAL parameter checks (D5 to D7)

Each statement of `Hdb.Spec.DecimalParameter` is proved in a module of its own
(`Hdb.Proofs.Shortened`, `Hdb.Proofs.FitFloating`, `Hdb.Proofs.FitFixed`); this file names the
results at the places the trace expects.
-/

namespace Hdb.Proofs

/-- FR-009-005: proof of `Hdb.Spec.shortenedPlain`. -/
theorem shortenedPlain : Hdb.Spec.shortenedPlain := Shortened.shortenedPlain

/-- FR-009-005: proof of `Hdb.Spec.shortenedIffParses`. -/
theorem shortenedIffParses : Hdb.Spec.shortenedIffParses := Shortened.shortenedIffParses

/-- FR-009-005: proof of `Hdb.Spec.shortenedPreservesFit`. -/
theorem shortenedPreservesFit : Hdb.Spec.shortenedPreservesFit := Shortened.shortenedPreservesFit

/-- FR-009-005: proof of `Hdb.Spec.shortenedIsShort`. -/
theorem shortenedIsShort : Hdb.Spec.shortenedIsShort := Shortened.shortenedIsShort

/-- FR-009-005: proof of `Hdb.Spec.renderSciParses`. -/
theorem renderSciParses : Hdb.Spec.renderSciParses := Shortened.renderSciParses

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingAsIs`. -/
theorem fitFloatingAsIs : Hdb.Spec.fitFloatingAsIs := FitFloating.fitFloatingAsIs

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingCorrupted`. -/
theorem fitFloatingCorrupted : Hdb.Spec.fitFloatingCorrupted := FitFloating.fitFloatingCorrupted

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingZero`. -/
theorem fitFloatingZero : Hdb.Spec.fitFloatingZero := FitFloating.fitFloatingZero

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingShortenedSound`. -/
theorem fitFloatingShortenedSound : Hdb.Spec.fitFloatingShortenedSound :=
  FitFloating.fitFloatingShortenedSound

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingShortenedComplete`. -/
theorem fitFloatingShortenedComplete : Hdb.Spec.fitFloatingShortenedComplete :=
  FitFloating.fitFloatingShortenedComplete

/-- FR-009-006: proof of `Hdb.Spec.fitFloatingNeverNotANumber`. -/
theorem fitFloatingNeverNotANumber : Hdb.Spec.fitFloatingNeverNotANumber :=
  FitFloating.fitFloatingNeverNotANumber

/-- FR-009-007: proof of `Hdb.Spec.fitFixedRange`. -/
theorem fitFixedRange : Hdb.Spec.fitFixedRange := FitFixed.fitFixedRange

end Hdb.Proofs
