@populate @rls
Feature: Sheets made by a populate task

  Background:
    Given the model has room layout sheet settings with a schedule for room "01.06"
    And the add-in has pushed the rooms, doors and FF&E
    And the model's sheets are in the sheet library
    And room "01.11" is captured as the test blueprint with sheet "50H- 01.11"

  Scenario: The sheet is made from the items just placed
    Given no test sheet or test view exists
    When a populate task with sheets is queued, overwrite layout on and overwrite sheet off
    And Revit runs the queued tasks
    Then the populate task completes
    And the sheet task completes
    And sheet "T1-01.11" holds 18 tags

  Scenario: An existing sheet is not replaced unless asked
    Given room "01.11" has a sheet made from library sheet "50H- 01.11"
    And the sheets, views and elevation markers are counted
    When a populate task with sheets is queued, overwrite layout on and overwrite sheet off
    And Revit runs the queued tasks
    Then the populate task completes
    And the sheet task is aborted
    And the task says "already exists"
    And sheet "T1-01.11" is still the same sheet

  Scenario: Overwrite replaces the sheet with one tagging the new items
    Given room "01.11" has a sheet made from library sheet "50H- 01.11"
    And the sheets, views and elevation markers are counted
    When a populate task with sheets is queued, overwrite layout on and overwrite sheet on
    And Revit runs the queued tasks
    Then the sheet task completes
    And sheet "T1-01.11" is a new sheet
    And sheet "T1-01.11" holds 18 tags
    And the view and elevation marker counts are unchanged

  Scenario: No sheet when the populate is refused
    Given no test sheet or test view exists
    When a populate task with sheets is queued, overwrite layout off and overwrite sheet on
    And Revit runs the queued tasks
    Then the populate task is aborted
    And the sheet task is aborted
    And the task says "no sheet was made"
    And sheet "T1-01.11" does not exist
