import json
import sys
import xml.etree.ElementTree as ET


def flaky_tests(report):
    for case in report.iter("testcase"):
        for failure in case:
            if failure.tag in ("flakyFailure", "flakyError"):
                message = "\n".join(filter(None, [failure.get("message"), *failure.itertext()]))
                yield {"test": f"{case.get('classname')}::{case.get('name')}",
                       "failure": message.strip() or failure.get("type") or failure.tag}


if __name__ == "__main__":
    print(json.dumps(list(flaky_tests(ET.parse(sys.stdin if sys.argv[1] == "-" else sys.argv[1])))))
