@blueprint @library
Feature: What the blueprint library refuses

  Background:
    Given the add-in has pushed the rooms, doors and FF&E
    And the model's sheets are in the sheet library
    And room "01.11" is captured as the test blueprint with sheet "50H- 01.11"

  Scenario: A change made from an old reading is a conflict
    Then a rename made from an old reading of the blueprint is refused as a conflict

  Scenario: An export imports again, but not over sheets another blueprint holds
    Then importing its export with its sheets is refused while they are bound to it
    And its export without sheets imports and resolves into room "01.11"

  Scenario: A blueprint not in use cannot be assigned
    Given the blueprint is marked not in use
    Then assigning it to room "01.10" is refused

  Scenario: An assignment can be deleted
    When the assignment is deleted
    Then the blueprint is assigned nowhere
