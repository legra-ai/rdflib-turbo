"""A warning that RDFLib gives about itself, for test files that cause it very often."""

import pytest

# RDFLib 7.6.0 reads its own deprecated `Dataset.default_context` for each triple that
# is added to or sought in a Dataset. A few test files caused 330,000 of these
# warnings, and pytest keeps every one. The filter names RDFLib's module, so that the
# same warning about our own code still appears.
DEFAULT_CONTEXT = pytest.mark.filterwarnings(
    "ignore:Dataset.default_context is deprecated:DeprecationWarning:rdflib.graph"
)
