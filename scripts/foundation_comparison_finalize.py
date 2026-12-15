"""Publish comparison status only after retaining final host evidence."""

from foundation_cohort_artifacts import write_json


def finalize(output, state, measurement, snapshot):
    try:
        write_json(output / "authority/host-end.json", snapshot())
    except Exception as error:
        state.update(status="NOT_PASSED", finalization_error=repr(error))
        if measurement is not None:
            measurement.state.update(status="NOT_PASSED", finalization_error=repr(error))
            measurement.save()
        raise
    finally:
        write_json(output / "request.json", state)
